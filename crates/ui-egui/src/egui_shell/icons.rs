//! Declarative SVG icon registry, bounded subset parser, `curvebook-render` rasterizer,
//! and pixel-snapped `egui::Context` texture cache (`docs/design-language.md` §8, V6.7, V8.2, V8.7).

use std::collections::BTreeMap;
use std::fmt;

use curvebook_chart::{ChartScene, FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_render::{RenderOptions, RenderTargetSpec, render_scene_with_options};
use egui::{Color32, ColorImage, Context, Id, Painter, Rect, TextureHandle, TextureOptions, Vec2, pos2};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

/// Maximum accepted SVG source size in bytes (256 KiB).
pub const MAX_SVG_BYTES: usize = 256 * 1024;
/// Maximum XML element nesting depth accepted by [`parse_svg_icon`].
pub const MAX_SVG_DEPTH: usize = 32;
/// Maximum total XML element count accepted by [`parse_svg_icon`].
pub const MAX_SVG_ELEMENTS: usize = 1024;
/// Maximum total [`PathCmd`] segments across a single parsed icon.
pub const MAX_PATH_ELEMENTS: usize = 8192;
/// Maximum coordinate magnitude permitted in parsed SVG geometry.
pub const MAX_SVG_COORD: f64 = 1_000_000.0;
/// Minimum non-degenerate `viewBox` width/height in SVG user units.
pub const MIN_VIEWBOX_EXTENT: f64 = 1e-4;
/// Maximum rasterized physical icon dimension in pixels per axis.
pub const MAX_ICON_PX: u16 = 512;
/// Maximum cached per-size icon textures retained in `egui::Context` temporary storage.
const MAX_CACHED_ICON_TEXTURES: usize = 512;
/// Maximum number of dash segments accepted in a `stroke-dasharray` attribute.
const MAX_DASH_SEGMENTS: usize = 16;

/// Cubic Bezier handle length factor for approximating a 90-degree circular arc.
const CIRCLE_KAPPA: f64 = 0.552_284_749_830_793_6;

/// Canonical logical-point icon sizes (`docs/design-language.md` V8.1, `R31.7`).
pub const ICON_TOOLBAR_PT: f32 = 22.0;
/// Slightly heavier optical size for non-anchor 3-tone toolbar landmark heroes (`New`, `+ Constant`, `Interpret`, `Export`).
pub const ICON_TOOLBAR_HERO_PT: f32 = 24.0;
/// Large glyph size for two-row `60 × 76 pt` labelled toolbar anchor buttons (`Save`, `Paste`, `Analyze`; `V8.1`, `D17`).
pub const ICON_TOOLBAR_ANCHOR_PT: f32 = 32.0;
pub const ICON_INLINE_PT: f32 = 16.0;
pub const ICON_TEXT_PT: f32 = 14.0;
pub const ICON_BADGE_PT: f32 = 12.0;

/// Opacity of a disabled toolbar-band glyph in Light mode: the same ink, faded rather than greyed (`docs/design-language.md` §8).
pub const TOOLBAR_DISABLED_ALPHA: f32 = 0.35;

/// Theme-aware disabled glyph opacity so dimmed toolbar/status icons stay legible on dark charcoal
/// (`Dark`) and pure `#000000` (`HighContrast`) backgrounds while still reading as disabled.
#[must_use]
pub const fn toolbar_disabled_alpha(mode: crate::theme::UiThemeMode) -> f32 {
    match mode {
        crate::theme::UiThemeMode::Light => TOOLBAR_DISABLED_ALPHA,
        crate::theme::UiThemeMode::Dark => 0.52,
        crate::theme::UiThemeMode::HighContrast => 0.65,
    }
}

/// Icon weight (`docs/design-language.md` §8, V8.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IconWeight {
    /// Outline weight used at rest on actions, badges, rails, and tabs.
    Regular,
    /// Filled weight used strictly for selected/open rails, tabs, and toggles (V8.7).
    Fill,
    /// Solid single-colour Material Symbols Rounded (or CurveBook-own solid) glyph for chrome and toolbar (§8, V8.2).
    Toolbar,
}

/// Flexoki accent ink for toolbar and chrome icons (`docs/design-language.md` §2, §8).
///
/// The captioned toolbar band keeps ~80% of glyphs `Neutral` and uses 3 landmark tones (`Cyan` for
/// creation, `Purple` for analysis, `Blue` for export) without resting button backgrounds; `Red` is
/// reserved for font colour and hover/press destructive feedback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToolbarIconInk {
    #[default]
    Neutral,
    Blue,
    Cyan,
    Purple,
    Orange,
    Red,
}

impl ToolbarIconInk {
    /// Resolve this ink to its theme colour (`Neutral` uses the softer Flexoki `icon_ink_neutral`
    /// so neutral peers recede cleanly behind the 3-tone coloured landmarks).
    #[must_use]
    pub const fn color(self, tokens: &super::Tokens) -> Color32 {
        match self {
            Self::Neutral => tokens.icon_ink_neutral,
            Self::Blue => tokens.icon_ink_blue,
            Self::Cyan => tokens.icon_ink_cyan,
            Self::Purple => tokens.icon_ink_purple,
            Self::Orange => tokens.icon_ink_orange,
            Self::Red => tokens.icon_ink_red,
        }
    }
}

/// Declarative descriptor linking an [`IconId`] to its tracked SVG asset(s) (`V8.2`, `V8.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconSpec {
    pub id: IconId,
    /// Stable snake_case name describing the icon's visual motif.
    pub name: &'static str,
    /// Repository-relative path to the regular-weight SVG source.
    pub regular_asset_path: &'static str,
    /// Embedded regular-weight SVG source.
    pub regular_svg: &'static str,
    /// Optional repository-relative path to the fill-weight SVG source (V8.7).
    pub fill_asset_path: Option<&'static str>,
    /// Optional embedded fill-weight SVG source (V8.7).
    pub fill_svg: Option<&'static str>,
    /// Optional repository-relative path to the solid toolbar-band glyph (§8, V8.2).
    pub toolbar_asset_path: Option<&'static str>,
    /// Optional embedded solid toolbar-band glyph (§8, V8.2).
    pub toolbar_svg: Option<&'static str>,
}

macro_rules! define_icon_registry {
    (
        $(
            $variant:ident => ($name:literal, $reg_path:literal, $fill_path:tt, $tb_path:tt)
        ),* $(,)?
    ) => {
        /// Canonical registry IDs for CurveBook's vector UI icon set (`docs/design-language.md` V8.2).
        ///
        /// Variant names describe what each icon depicts rather than the command or surface meaning.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum IconId {
            $($variant,)*
        }

        /// Declarative icon registry table (`V8.2`).
        pub const ICON_REGISTRY: &[IconSpec] = &[
            $(
                IconSpec {
                    id: IconId::$variant,
                    name: $name,
                    regular_asset_path: concat!("assets/ui/icons/", $reg_path),
                    regular_svg: include_str!(concat!("../../../../assets/ui/icons/", $reg_path)),
                    fill_asset_path: define_icon_registry!(@opt_path $fill_path),
                    fill_svg: define_icon_registry!(@opt_svg $fill_path),
                    toolbar_asset_path: define_icon_registry!(@opt_path $tb_path),
                    toolbar_svg: define_icon_registry!(@opt_svg $tb_path),
                },
            )*
        ];

        impl IconId {
            /// Complete ordered list of all registered icon IDs.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// Look up this icon's declarative [`IconSpec`].
            #[must_use]
            pub const fn spec(self) -> &'static IconSpec {
                let mut idx = 0usize;
                while idx < ICON_REGISTRY.len() {
                    if matches_icon_id(ICON_REGISTRY[idx].id, self) {
                        return &ICON_REGISTRY[idx];
                    }
                    idx += 1;
                }
                &ICON_REGISTRY[0]
            }
        }
    };
    (@opt_path None) => { None };
    (@opt_path ($p:literal)) => { Some(concat!("assets/ui/icons/", $p)) };
    (@opt_svg None) => { None };
    (@opt_svg ($p:literal)) => { Some(include_str!(concat!("../../../../assets/ui/icons/", $p))) };
}

const fn matches_icon_id(a: IconId, b: IconId) -> bool {
    (a as usize) == (b as usize)
}

define_icon_registry! {
    AlignLeft => ("align_left", "base/align-left.svg", None, ("material/align_horizontal_left-fill.svg")),
    ArrowUUpLeft => ("arrow_u_up_left", "base/arrow-u-up-left.svg", None, ("material/undo-fill.svg")),
    ArrowUUpRight => ("arrow_u_up_right", "base/arrow-u-up-right.svg", None, ("material/redo-fill.svg")),
    ArrowsClockwise => ("arrows_clockwise", "base/arrows-clockwise.svg", None, ("material/sync-fill.svg")),
    Axes => ("axes", "axes.svg", None, ("axes_solid.svg")),
    BarChart => ("bar_chart", "bar_chart.svg", ("bar_chart_fill.svg"), ("material/bar_chart-fill.svg")),
    Bolt => ("bolt", "material/bolt-fill.svg", None, ("material/bolt-fill.svg")),
    BookOpen => ("book_open", "base/book-open.svg", None, ("material/menu_book-fill.svg")),
    BoxWhisker => ("box_whisker", "box_whisker.svg", None, ("material/candlestick_chart-fill.svg")),
    CaretDoubleLeft => ("caret_double_left", "base/caret-double-left.svg", None, None),
    CaretDoubleRight => ("caret_double_right", "base/caret-double-right.svg", None, None),
    CaretLeft => ("caret_left", "base/caret-left.svg", None, None),
    CaretRight => ("caret_right", "base/caret-right.svg", None, None),
    ChartDonut => ("chart_donut", "base/chart-donut.svg", None, None),
    ChartLineUp => ("chart_line_up", "base/chart-line-up.svg", None, ("material/show_chart-fill.svg")),
    Check => ("check", "base/check.svg", None, None),
    CheckCircle => ("check_circle", "base/check-circle.svg", ("base/check-circle-fill.svg"), None),
    CirclesThreePlus => ("circles_three_plus", "base/circles-three-plus.svg", None, ("material/workspaces-fill.svg")),
    ClipboardText => ("clipboard_text", "base/clipboard-text.svg", None, ("material/content_paste-fill.svg")),
    Code => ("code", "base/code.svg", None, None),
    ColumnsPlusRight => ("columns_plus_right", "base/columns-plus-right.svg", None, ("material/add_column_right-fill.svg")),
    ContingencyGrid => ("contingency_grid", "contingency_grid.svg", None, ("material/table_view-fill.svg")),
    Copy => ("copy", "base/copy.svg", None, ("material/content_copy-fill.svg")),
    CopySimple => ("copy_simple", "base/copy-simple.svg", None, None),
    Crop => ("crop", "base/crop.svg", None, ("material/crop-fill.svg")),
    Crosshair => ("crosshair", "base/crosshair.svg", ("base/crosshair-fill.svg"), None),
    CurveBookMark => ("curvebook_mark", "curvebook_mark_duotone.svg", None, None),
    CurveFit => ("curve_fit", "curve_fit.svg", None, ("curve_fit_solid.svg")),
    CurvePlus => ("curve_plus", "analyze.svg", None, ("material/query_stats-fill.svg")),
    DecimalZero => ("decimal_zero", "decimal_zero.svg", None, ("material/decimal_increase-fill.svg")),
    DiagnosticPlot => ("diagnostic_plot", "diagnostic_plot.svg", None, None),
    Dice => ("dice", "material/casino-fill.svg", None, ("material/casino-fill.svg")),
    DotsThree => ("dots_three", "base/dots-three.svg", None, ("material/more_horiz-fill.svg")),
    DotsThreeCircle => ("dots_three_circle", "base/dots-three-circle.svg", None, None),
    DownloadSimple => ("download_simple", "base/download-simple.svg", None, None),
    ExcludeCell => ("exclude_cell", "exclude_cell.svg", None, ("material/grid_off-fill.svg")),
    Export => ("export", "base/export.svg", None, ("material/ios_share-fill.svg")),
    ExportTable => ("export_table", "export_table.svg", None, ("material/output-fill.svg")),
    Eye => ("eye", "material/visibility-fill.svg", None, ("material/visibility-fill.svg")),
    FilePlus => ("file_plus", "base/file-plus.svg", None, ("material/note_add-fill.svg")),
    FileText => ("file_text", "base/file-text.svg", None, ("material/description-fill.svg")),
    FloppyDisk => ("floppy_disk", "base/floppy-disk.svg", None, ("material/save-fill.svg")),
    FlowArrow => ("flow_arrow", "base/flow-arrow.svg", None, ("material/schema-fill.svg")),
    Folder => ("folder", "base/folder.svg", ("base/folder-fill.svg"), None),
    FolderOpen => ("folder_open", "base/folder-open.svg", None, ("material/folder_open-fill.svg")),
    Function => ("function", "base/function.svg", ("base/function-fill.svg"), ("material/function-fill.svg")),
    Funnel => ("funnel", "base/funnel.svg", ("base/funnel-fill.svg"), ("material/filter_alt-fill.svg")),
    Gear => ("gear", "base/gear.svg", None, None),
    GitFork => ("git_fork", "base/git-fork.svg", ("base/git-fork-fill.svg"), ("material/alt_route-fill.svg")),
    GithubLogo => ("github_logo", "base/github-logo.svg", None, None),
    Globe => ("globe", "globe.svg", None, None),
    HeatmapGrid => ("heatmap_grid", "heatmap_grid.svg", None, ("material/grid_on-fill.svg")),
    Histogram => ("histogram", "histogram.svg", None, ("histogram_solid.svg")),
    House => ("house", "base/house.svg", ("base/house-fill.svg"), ("material/home-fill.svg")),
    Image => ("image", "base/image.svg", None, ("material/image-fill.svg")),
    ImportTable => ("import_table", "import_table.svg", None, ("material/input-fill.svg")),
    InfoCircle => ("info_circle", "base/info.svg", ("base/info-fill.svg"), None),
    InfoCircleDoc => ("info_circle_doc", "info_sheet.svg", ("info_sheet_fill.svg"), ("material/description-fill.svg")),
    LayoutMosaic => ("layout_mosaic", "layout_mosaic.svg", ("layout_mosaic_fill.svg"), ("material/dashboard-fill.svg")),
    LettersAbc => ("letters_abc", "material/abc-fill.svg", None, ("material/abc-fill.svg")),
    Link => ("link", "base/link.svg", None, ("material/link-fill.svg")),
    LinkBreak => ("link_break", "base/link-break.svg", None, None),
    ListBullets => ("list_bullets", "base/list-bullets.svg", None, None),
    ListChecks => ("list_checks", "interpret.svg", None, ("material/checklist-fill.svg")),
    ListNumbers => ("list_numbers", "base/list-numbers.svg", None, None),
    MagnifyingGlass => ("magnifying_glass", "base/magnifying-glass.svg", ("base/magnifying-glass-fill.svg"), ("material/search-fill.svg")),
    Minus => ("minus", "base/minus.svg", None, None),
    MinusCircle => ("minus_circle", "base/minus-circle.svg", None, ("material/do_not_disturb_on-fill.svg")),
    Note => ("note", "base/note.svg", None, None),
    PairwiseBrackets => ("pairwise_brackets", "pairwise_brackets.svg", None, ("pairwise_brackets_solid.svg")),
    Palette => ("palette", "base/palette.svg", None, ("material/palette-fill.svg")),
    PcaBiplot => ("pca_biplot", "pca_biplot.svg", None, ("material/bubble_chart-fill.svg")),
    PencilSimple => ("pencil_simple", "base/pencil-simple.svg", None, ("material/edit-fill.svg")),
    PlateMap => ("plate_map", "plate_map.svg", ("plate_map_fill.svg"), None),
    Plus => ("plus", "base/plus.svg", None, None),
    PlusCircle => ("plus_circle", "base/plus-circle.svg", None, ("material/add_circle-fill.svg")),
    Printer => ("printer", "base/printer.svg", None, ("material/print-fill.svg")),
    Prohibit => ("prohibit", "base/prohibit.svg", None, None),
    PushPin => ("push_pin", "base/push-pin.svg", ("base/push-pin-fill.svg"), None),
    Question => ("question", "base/question.svg", None, ("material/help-fill.svg")),
    Quotes => ("quotes", "quotes.svg", None, ("material/format_quote-fill.svg")),
    Ruler => ("ruler", "base/ruler.svg", ("base/ruler-fill.svg"), ("material/straighten-fill.svg")),
    Scales => ("scales", "base/scales.svg", None, ("material/balance-fill.svg")),
    ScatterCurve => ("scatter_curve", "scatter_curve.svg", ("scatter_curve_fill.svg"), ("material/scatter_plot-fill.svg")),
    ScatterDots => ("scatter_dots", "scatter_dots.svg", None, ("material/grain-fill.svg")),
    Scissors => ("scissors", "base/scissors.svg", None, ("material/content_cut-fill.svg")),
    SealCheck => ("seal_check", "base/seal-check.svg", None, ("material/verified-fill.svg")),
    Shapes => ("shapes", "base/shapes.svg", None, ("material/category-fill.svg")),
    Shuffle => ("shuffle", "base/shuffle.svg", None, ("material/shuffle-fill.svg")),
    SidebarRight => ("sidebar_right", "sidebar_right.svg", ("sidebar_right_fill.svg"), ("material/right_panel_open-fill.svg")),
    SidebarSimple => ("sidebar_simple", "base/sidebar-simple.svg", ("base/sidebar-simple-fill.svg"), ("material/left_panel_open-fill.svg")),
    Sigma => ("sigma", "sigma.svg", ("sigma_fill.svg"), ("material/functions-fill.svg")),
    Sliders => ("sliders", "parameters.svg", None, ("material/tune-fill.svg")),
    SlidersHorizontal => ("sliders_horizontal", "base/sliders-horizontal.svg", None, ("material/format_paint-fill.svg")),
    Snowflake => ("snowflake", "base/snowflake.svg", ("base/snowflake-fill.svg"), ("material/ac_unit-fill.svg")),
    SortAscending => ("sort_ascending", "base/sort-ascending.svg", None, None),
    SortAz => ("sort_az", "sort_az.svg", None, ("material/sort_by_alpha-fill.svg")),
    SquareSplitHorizontal => ("square_split_horizontal", "base/square-split-horizontal.svg", ("base/square-split-horizontal-fill.svg"), ("material/vertical_split-fill.svg")),
    SquaresFour => ("squares_four", "base/squares-four.svg", ("base/squares-four-fill.svg"), None),
    Stack => ("stack", "base/stack.svg", None, ("material/flip_to_front-fill.svg")),
    StackPlus => ("stack_plus", "base/stack-plus.svg", None, ("material/library_add-fill.svg")),
    Sticker => ("sticker", "base/sticker.svg", None, ("material/sticky_note_2-fill.svg")),
    SurvivalSteps => ("survival_steps", "survival_steps.svg", None, ("survival_steps_solid.svg")),
    Swap => ("swap", "base/swap.svg", None, ("material/swap_horiz-fill.svg")),
    SwapVertical => ("swap_vertical", "material/swap_vert-fill.svg", None, ("material/swap_vert-fill.svg")),
    Table => ("table", "table.svg", ("table_fill.svg"), ("material/table-fill.svg")),
    Tag => ("tag", "base/tag.svg", None, ("material/sell-fill.svg")),
    TextAa => ("text_aa", "base/text-aa.svg", None, ("material/match_case-fill.svg")),
    TextAlignLeft => ("text_align_left", "base/text-align-left.svg", None, ("material/format_align_left-fill.svg")),
    TextB => ("text_b", "base/text-b.svg", None, ("material/format_bold-fill.svg")),
    TextColor => ("text_color", "material/format_color_text-fill.svg", None, ("material/format_color_text-fill.svg")),
    TextDecrease => ("text_decrease", "material/text_decrease-fill.svg", None, ("material/text_decrease-fill.svg")),
    TextH => ("text_h", "base/text-h.svg", None, None),
    TextIncrease => ("text_increase", "material/text_increase-fill.svg", None, ("material/text_increase-fill.svg")),
    TextItalic => ("text_italic", "base/text-italic.svg", None, ("material/format_italic-fill.svg")),
    TextUnderline => ("text_underline", "base/text-underline.svg", None, ("material/format_underlined-fill.svg")),
    Textbox => ("textbox", "base/textbox.svg", None, ("material/text_fields-fill.svg")),
    Trash => ("trash", "base/trash.svg", None, ("material/delete-fill.svg")),
    TreeStructure => ("tree_structure", "base/tree-structure.svg", ("base/tree-structure-fill.svg"), ("material/account_tree-fill.svg")),
    ViolinPlot => ("violin_plot", "violin_plot.svg", None, None),
    WarningTriangle => ("warning_triangle", "base/warning.svg", ("base/warning-fill.svg"), None),
    WizardHat => ("wizard_hat", "wizard_hat_solid.svg", None, ("wizard_hat_solid.svg")),
    X => ("x", "base/x.svg", None, None),
    XCircle => ("x_circle", "base/x-circle.svg", ("base/x-circle-fill.svg"), None),
}

/// Canonical sheet-section icon (`docs/design-language.md` V8.2).
#[must_use]
pub const fn sheet_section_icon(section: curvebook_doc::SheetSection) -> IconId {
    match section {
        curvebook_doc::SheetSection::Data => IconId::Table,
        curvebook_doc::SheetSection::Info => IconId::InfoCircleDoc,
        curvebook_doc::SheetSection::Analyses => IconId::Sigma,
        curvebook_doc::SheetSection::Graphs => IconId::ScatterCurve,
        curvebook_doc::SheetSection::Layouts => IconId::LayoutMosaic,
    }
}

/// Resolve the plot-family [`IconId`] for an individual [`curvebook_doc::GraphSheet`] row in the
/// Navigator and Family tree (`docs/design-language.md` V8.2).
#[must_use]
pub fn graph_sheet_icon(gs: &curvebook_doc::GraphSheet) -> IconId {
    use curvebook_doc::{DiagnosticPlotKind, GraphKind, GraphicalDataObject};
    let first_gdo = gs.spec.series.first().map(|s| &s.gdo);
    match gs.spec.kind {
        GraphKind::Xy => match first_gdo {
            Some(GraphicalDataObject::ScatterAndLine { line: Some(_), .. }) => IconId::ScatterCurve,
            _ => IconId::ScatterDots,
        },
        GraphKind::Column => match first_gdo {
            Some(GraphicalDataObject::BoxAndWhisker { .. }) => IconId::BoxWhisker,
            Some(GraphicalDataObject::Violin { .. }) => IconId::ViolinPlot,
            Some(GraphicalDataObject::AlignedDotPlot { .. }) => IconId::ScatterDots,
            Some(GraphicalDataObject::BeforeAfterLines { .. }) => IconId::ScatterCurve,
            _ => IconId::BarChart,
        },
        GraphKind::Histogram => IconId::Histogram,
        GraphKind::Grouped | GraphKind::Contingency => IconId::BarChart,
        GraphKind::Survival => IconId::SurvivalSteps,
        GraphKind::PartsOfWhole => IconId::ChartDonut,
        GraphKind::MultipleVariables => IconId::ScatterDots,
        GraphKind::Diagnostic(diag) => match diag {
            DiagnosticPlotKind::Heatmap | DiagnosticPlotKind::ParameterCorrelationHeatmap => IconId::HeatmapGrid,
            DiagnosticPlotKind::Volcano
            | DiagnosticPlotKind::BlandAltman
            | DiagnosticPlotKind::ResidualPlot
            | DiagnosticPlotKind::HomoscedasticityPlot
            | DiagnosticPlotKind::ActualVsPredictedPlot
            | DiagnosticPlotKind::ResidualVsRowPlot => IconId::ScatterDots,
            DiagnosticPlotKind::ForestPlot | DiagnosticPlotKind::EstimationPlot => IconId::BoxWhisker,
            DiagnosticPlotKind::RocCurve
            | DiagnosticPlotKind::NormalQqPlot
            | DiagnosticPlotKind::LognormalQqPlot
            | DiagnosticPlotKind::Dendrogram
            | DiagnosticPlotKind::PcaBiplot
            | DiagnosticPlotKind::GapStatisticPlot => IconId::DiagnosticPlot,
        },
    }
}

/// Declarative descriptor linking a [`ThumbnailGlyphKind`](crate::dialogs_canvas::ThumbnailGlyphKind)
/// to its tracked two-colour schematic SVG asset (`docs/design-language.md` §7, V8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbnailSpec {
    pub kind: crate::dialogs_canvas::ThumbnailGlyphKind,
    pub name: &'static str,
    pub asset_path: &'static str,
    pub svg: &'static str,
}

macro_rules! define_thumbnail_registry {
    (
        $(
            $variant:ident => ($name:literal, $path:literal)
        ),* $(,)?
    ) => {
        /// Complete declarative registry of two-colour graph-type thumbnail SVGs (`V8.2`).
        pub const THUMBNAIL_REGISTRY: &[ThumbnailSpec] = &[
            $(
                ThumbnailSpec {
                    kind: crate::dialogs_canvas::ThumbnailGlyphKind::$variant,
                    name: $name,
                    asset_path: concat!("assets/ui/thumbnails/", $path),
                    svg: include_str!(concat!("../../../../assets/ui/thumbnails/", $path)),
                },
            )*
        ];
    };
}

define_thumbnail_registry! {
    Scatter => ("xy_scatter", "xy_scatter.svg"),
    ScatterLine => ("xy_scatter_line", "xy_scatter_line.svg"),
    BarReplicates => ("bar_replicates", "bar_replicates.svg"),
    BeforeAfter => ("before_after", "before_after.svg"),
    BoxWhisker => ("box_whisker", "box_whisker.svg"),
    Violin => ("violin", "violin.svg"),
    Raincloud => ("raincloud", "raincloud.svg"),
    AlignedDot => ("aligned_dot", "aligned_dot.svg"),
    GroupedInterleaved => ("grouped_interleaved", "grouped_interleaved.svg"),
    StackedBar => ("stacked_bar", "stacked_bar.svg"),
    GroupedSuperimposed => ("grouped_superimposed", "grouped_superimposed.svg"),
    KaplanMeier => ("kaplan_meier", "kaplan_meier.svg"),
    Donut => ("donut", "donut.svg"),
    BubbleScatter => ("bubble_scatter", "bubble_scatter.svg"),
    Heatmap => ("heatmap", "heatmap.svg"),
    Volcano => ("volcano", "volcano.svg"),
    BlandAltman => ("bland_altman", "bland_altman.svg"),
    RocCurve => ("roc_curve", "roc_curve.svg"),
    ForestPlot => ("forest_plot", "forest_plot.svg"),
    ResidualPlot => ("residual_plot", "residual_plot.svg"),
    NormalQqPlot => ("normal_qq", "normal_qq.svg"),
    LognormalQqPlot => ("lognormal_qq", "lognormal_qq.svg"),
    Histogram => ("histogram", "histogram.svg"),
    CumulativeFrequency => ("cumulative_frequency", "cumulative_frequency.svg"),
    Dendrogram => ("dendrogram", "dendrogram.svg"),
    PcaBiplot => ("pca_biplot", "pca_biplot.svg"),
    EstimationPlot => ("estimation_plot", "estimation_plot.svg"),
}

/// Look up the [`ThumbnailSpec`] for `kind`.
#[must_use]
pub const fn thumbnail_spec(kind: crate::dialogs_canvas::ThumbnailGlyphKind) -> &'static ThumbnailSpec {
    let mut idx = 0usize;
    while idx < THUMBNAIL_REGISTRY.len() {
        if (THUMBNAIL_REGISTRY[idx].kind as usize) == (kind as usize) {
            return &THUMBNAIL_REGISTRY[idx];
        }
        idx += 1;
    }
    &THUMBNAIL_REGISTRY[0]
}

impl IconId {
    /// Stable snake_case icon name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    /// Whether this icon provides a distinct filled weight asset (`V8.7`).
    #[must_use]
    pub const fn has_fill(self) -> bool {
        self.spec().fill_svg.is_some()
    }

    /// Whether this icon provides a solid toolbar-band glyph (§8, V8.2).
    #[must_use]
    pub const fn has_toolbar(self) -> bool {
        self.spec().toolbar_svg.is_some()
    }

    /// Effective cached weight for `requested` (`Regular` fallback when no fill/toolbar asset exists).
    #[must_use]
    pub const fn effective_weight(self, requested: IconWeight) -> IconWeight {
        match requested {
            IconWeight::Regular => IconWeight::Regular,
            IconWeight::Fill if self.has_fill() => IconWeight::Fill,
            IconWeight::Toolbar if self.has_toolbar() => IconWeight::Toolbar,
            IconWeight::Fill | IconWeight::Toolbar => IconWeight::Regular,
        }
    }

    /// Embedded SVG source for `requested` weight (falling back to regular if absent).
    #[must_use]
    pub const fn svg_source(self, requested: IconWeight) -> &'static str {
        let spec = self.spec();
        match requested {
            IconWeight::Fill => match spec.fill_svg {
                Some(svg) => svg,
                None => spec.regular_svg,
            },
            IconWeight::Toolbar => match spec.toolbar_svg {
                Some(svg) => svg,
                None => spec.regular_svg,
            },
            IconWeight::Regular => spec.regular_svg,
        }
    }
}

/// Typed errors produced by SVG icon parsing and rasterization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgIconError {
    EmptyInput,
    InputTooLarge { bytes: usize, max_bytes: usize },
    TooDeep { depth: usize, max_depth: usize },
    TooManyElements { count: usize, max_elements: usize },
    TooManyPathElements { count: usize, max_elements: usize },
    XmlSyntax { detail: String },
    MissingRootSvg,
    InvalidViewBox { detail: String },
    InvalidNumber { attr: String, value: String },
    NegativeDimension { attr: String, value: String },
    InvalidPaint { attr: String, value: String },
    InvalidLineCap { value: String },
    InvalidLineJoin { value: String },
    InvalidFillRule { value: String },
    InvalidPathData { detail: String },
    InvalidPoints { detail: String },
    UnsupportedElement { tag: String },
    NonFiniteGeometry,
    InvalidPixelSize { width: u16, height: u16 },
    StrokeTooWideForTarget { width_px: u32 },
}

impl fmt::Display for SvgIconError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "SVG icon source is empty"),
            Self::InputTooLarge { bytes, max_bytes } => write!(f, "SVG source is {bytes} bytes (max {max_bytes})"),
            Self::TooDeep { depth, max_depth } => write!(f, "SVG element nesting depth {depth} exceeds max {max_depth}"),
            Self::TooManyElements { count, max_elements } => write!(f, "SVG element count {count} exceeds max {max_elements}"),
            Self::TooManyPathElements { count, max_elements } => write!(f, "SVG path segment count {count} exceeds max {max_elements}"),
            Self::XmlSyntax { detail } => write!(f, "SVG XML syntax error: {detail}"),
            Self::MissingRootSvg => write!(f, "SVG document is missing a root <svg> element"),
            Self::InvalidViewBox { detail } => write!(f, "invalid SVG viewBox: {detail}"),
            Self::InvalidNumber { attr, value } => write!(f, "invalid numeric value for `{attr}`: `{value}`"),
            Self::NegativeDimension { attr, value } => write!(f, "negative value not allowed for `{attr}`: `{value}`"),
            Self::InvalidPaint { attr, value } => write!(f, "invalid paint value for `{attr}`: `{value}`"),
            Self::InvalidLineCap { value } => write!(f, "invalid stroke-linecap `{value}`"),
            Self::InvalidLineJoin { value } => write!(f, "invalid stroke-linejoin `{value}`"),
            Self::InvalidFillRule { value } => write!(f, "invalid fill-rule `{value}`"),
            Self::InvalidPathData { detail } => write!(f, "invalid SVG path data: {detail}"),
            Self::InvalidPoints { detail } => write!(f, "invalid SVG points list: {detail}"),
            Self::UnsupportedElement { tag } => write!(f, "unsupported SVG element <{tag}>"),
            Self::NonFiniteGeometry => write!(f, "SVG geometry contains non-finite or out-of-range coordinates"),
            Self::InvalidPixelSize { width, height } => write!(f, "invalid icon target dimensions {width}x{height}"),
            Self::StrokeTooWideForTarget { width_px } => write!(f, "effective SVG stroke width ({width_px} px) exceeds safe render limit"),
        }
    }
}

impl std::error::Error for SvgIconError {}

/// Semantic colour slot referenced by an SVG shape (`docs/design-language.md` V8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum PaintSlot {
    /// Primary foreground ink (`currentColor`, `var(--cb-primary, ...)`, or literal color).
    #[default]
    Primary,
    /// Secondary data accent (`var(--cb-secondary, ...)`).
    Secondary,
    /// Muted structural scaffolding such as axes and reference guides (`var(--cb-muted, ...)`).
    Muted,
    /// Multi-pane Flexoki brand mark slots (`var(--cb-brand-1)` .. `var(--cb-brand-5)`).
    Brand(u8),
}

/// Multi-slot theme palette used to rasterize toolbar icons, brand mark, and graph thumbnails (`V8.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IconPalette {
    pub primary: [u8; 4],
    pub secondary: [u8; 4],
    pub muted: [u8; 4],
    pub brand: Option<[[u8; 4]; 5]>,
}

impl IconPalette {
    /// Build an [`IconPalette`] from three `egui::Color32` theme tokens.
    #[must_use]
    pub const fn from_colors(primary: Color32, secondary: Color32, muted: Color32) -> Self {
        Self { primary: primary.to_array(), secondary: secondary.to_array(), muted: muted.to_array(), brand: None }
    }

    /// Canonical two-colour data palette for schematic graph-type thumbnails (`V8.2`).
    #[must_use]
    pub const fn graph_thumbnail(tokens: &super::Tokens) -> Self {
        Self::from_colors(tokens.graph_thumb_primary, tokens.graph_thumb_secondary, tokens.graph_thumb_muted)
    }

    /// Canonical solid single-colour palette for captioned toolbar-band glyphs (`docs/design-language.md` §2, §8).
    ///
    /// Every slot resolves to the group's Flexoki ink so the glyph reads as one full-strength silhouette
    /// (the squint rule). Disabled glyphs keep their ink at `35%` opacity instead of switching to grey,
    /// and the primary CTA renders `on_accent` over its filled button.
    #[must_use]
    pub fn toolbar_solid(tokens: &super::Tokens, ink: ToolbarIconInk, enabled: bool, primary_cta: bool) -> Self {
        let disabled_alpha = toolbar_disabled_alpha(tokens.mode);
        let color = if primary_cta && enabled {
            tokens.on_accent
        } else if primary_cta {
            tokens.on_accent.gamma_multiply(disabled_alpha)
        } else if enabled {
            ink.color(tokens)
        } else {
            ink.color(tokens).gamma_multiply(disabled_alpha)
        };
        Self::from_colors(color, color, color)
    }

    /// Canonical 5-pane Flexoki palette for CurveBook's toolbar brand mark.
    ///
    /// Pairs a neutral outline (`outline`) with Flexoki Blue, Cyan, Yellow, Orange, and
    /// Red across the five panes (`--cb-brand-1` .. `--cb-brand-5`), echoing the cool-to-warm
    /// seven-pane emblem in the toolbar's Flexoki palette.
    #[must_use]
    pub const fn brand_duotone(tokens: &super::Tokens, outline: Color32, enabled: bool) -> Self {
        if !enabled {
            let d = tokens.text_disabled.to_array();
            Self { primary: d, secondary: d, muted: d, brand: Some([d, d, d, d, d]) }
        } else {
            // Flexoki 400 luminous fills keep all four panes crisp and distinct inside the neutral outline in both Light and Dark.
            let brand_colors = match tokens.mode {
                crate::theme::UiThemeMode::HighContrast => [
                    [0x66, 0xA0, 0xC8, 0xFF], // Flexoki blue-300
                    [0x5A, 0xBD, 0xAC, 0xFF], // Flexoki cyan-300
                    [0xEC, 0xCB, 0x60, 0xFF], // Flexoki yellow-300
                    [0xEC, 0x8B, 0x49, 0xFF], // Flexoki orange-300
                    [0xE8, 0x70, 0x5F, 0xFF], // Flexoki red-300
                ],
                crate::theme::UiThemeMode::Light | crate::theme::UiThemeMode::Dark => [
                    [0x43, 0x85, 0xBE, 0xFF], // Flexoki blue-400
                    [0x3A, 0xA9, 0x9F, 0xFF], // Flexoki cyan-400
                    [0xD0, 0xA2, 0x15, 0xFF], // Flexoki yellow-400
                    [0xDA, 0x70, 0x2C, 0xFF], // Flexoki orange-400
                    [0xD1, 0x4D, 0x41, 0xFF], // Flexoki red-400
                ],
            };
            Self {
                primary: outline.to_array(),
                secondary: tokens.icon_ink_blue.to_array(),
                muted: tokens.icon_ink_orange.to_array(),
                brand: Some(brand_colors),
            }
        }
    }

    /// Canonical palette for 14–20 pt Navigator and Family-tree graph icons (`V8.2`).
    ///
    /// Resting unselected rows pair neutral foreground ink with the restrained primary data tone
    /// and muted axes; disabled, active, and lineage-highlighted rows collapse to their state
    /// colour with dimmed scaffolding so selection and provenance cues stay unambiguous (`V2.3`).
    #[must_use]
    pub fn navigator_graph(tokens: &super::Tokens, enabled: bool, active: bool, in_chain: bool) -> Self {
        if !enabled {
            Self::from_colors(tokens.text_disabled, tokens.text_disabled, tokens.text_disabled.gamma_multiply(0.55))
        } else if active {
            let fg = tokens.selected_accent_text();
            Self::from_colors(fg, fg, fg.gamma_multiply(0.55))
        } else if in_chain {
            Self::from_colors(tokens.accent, tokens.accent, tokens.accent.gamma_multiply(0.55))
        } else {
            Self::from_colors(tokens.icon, tokens.graph_thumb_primary, tokens.graph_thumb_muted)
        }
    }

    fn color_for(self, slot: PaintSlot, alpha_scale: f32) -> RenderRgba {
        let [r, g, b, a] = match slot {
            PaintSlot::Primary => self.primary,
            PaintSlot::Secondary => self.secondary,
            PaintSlot::Muted => self.muted,
            PaintSlot::Brand(idx) => self.brand.and_then(|arr| arr.get(usize::from(idx)).copied()).unwrap_or(self.secondary),
        };
        let [sr, sg, sb, sa] = Color32::from_rgba_premultiplied(r, g, b, a).to_srgba_unmultiplied(); // design-token-exempt: unpremultiply resolved IconPalette token bytes
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let eff_a = (f32::from(sa) * alpha_scale.clamp_or_lo(0.0, 1.0)).round().clamp_or_lo(0.0, 255.0) as u8;
        Rgba8::rgba(sr, sg, sb, eff_a) // design-token-exempt: bridge resolved theme token color to curvebook_render Rgba8
    }
}

type RenderRgba = Rgba8;

/// Fill specification parsed from an SVG shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SvgFillStyle {
    pub rule: FillRule,
    pub slot: PaintSlot,
    pub alpha: f32,
}

/// Stroke specification parsed from an SVG shape.
#[derive(Debug, Clone, PartialEq)]
pub struct SvgStrokeStyle {
    pub width: f64,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: f64,
    pub slot: PaintSlot,
    pub alpha: f32,
    pub dash_pattern: Vec<f64>,
}

/// One vector draw command parsed from an SVG icon into a [`Path2D`].
#[derive(Debug, Clone, PartialEq)]
pub struct SvgDrawCommand {
    pub path: Path2D,
    pub fill: Option<SvgFillStyle>,
    pub stroke: Option<SvgStrokeStyle>,
}

/// Parsed SVG icon ready for resolution-independent rasterization.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSvgIcon {
    pub view_box: RectPt,
    pub commands: Vec<SvgDrawCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaintKind {
    None,
    Slot(PaintSlot),
}

#[derive(Debug, Clone)]
struct PresentationState {
    fill: PaintKind,
    fill_rule: FillRule,
    fill_opacity: f64,
    stroke: PaintKind,
    stroke_width: f64,
    stroke_cap: LineCap,
    stroke_join: LineJoin,
    stroke_miter_limit: f64,
    stroke_opacity: f64,
    stroke_dasharray: Vec<f64>,
    opacity: f64,
}

impl Default for PresentationState {
    fn default() -> Self {
        Self {
            fill: PaintKind::Slot(PaintSlot::Primary),
            fill_rule: FillRule::NonZero,
            fill_opacity: 1.0,
            stroke: PaintKind::None,
            stroke_width: 1.0,
            stroke_cap: LineCap::Butt,
            stroke_join: LineJoin::Miter,
            stroke_miter_limit: 4.0,
            stroke_opacity: 1.0,
            stroke_dasharray: Vec::new(),
            opacity: 1.0,
        }
    }
}

impl PresentationState {
    fn resolve_fill(&self) -> Option<SvgFillStyle> {
        let PaintKind::Slot(slot) = self.fill else {
            return None;
        };
        let alpha = (self.fill_opacity * self.opacity).clamp_or_lo(0.0, 1.0);
        if alpha <= 0.0 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        Some(SvgFillStyle { rule: self.fill_rule, slot, alpha: alpha as f32 })
    }

    fn resolve_stroke(&self) -> Option<SvgStrokeStyle> {
        let PaintKind::Slot(slot) = self.stroke else {
            return None;
        };
        if self.stroke_width <= 0.0 {
            return None;
        }
        let alpha = (self.stroke_opacity * self.opacity).clamp_or_lo(0.0, 1.0);
        if alpha <= 0.0 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        Some(SvgStrokeStyle {
            width: self.stroke_width,
            cap: self.stroke_cap,
            join: self.stroke_join,
            miter_limit: self.stroke_miter_limit,
            slot,
            alpha: alpha as f32,
            dash_pattern: self.stroke_dasharray.clone(),
        })
    }
}

fn validate_coord(val: f64) -> Result<f64, SvgIconError> {
    if val.is_finite() && val.abs() <= MAX_SVG_COORD { Ok(val) } else { Err(SvgIconError::NonFiniteGeometry) }
}

fn parse_svg_number(attr: &str, raw: &str) -> Result<f64, SvgIconError> {
    let trimmed = raw.trim();
    let stripped = trimmed.strip_suffix("px").map_or(trimmed, str::trim);
    let val: f64 = stripped.parse().map_err(|_| SvgIconError::InvalidNumber { attr: attr.to_owned(), value: raw.to_owned() })?;
    if !val.is_finite() || val.abs() > MAX_SVG_COORD {
        return Err(SvgIconError::InvalidNumber { attr: attr.to_owned(), value: raw.to_owned() });
    }
    Ok(val)
}

fn parse_non_negative_number(attr: &str, raw: &str) -> Result<f64, SvgIconError> {
    let val = parse_svg_number(attr, raw)?;
    if val < 0.0 {
        return Err(SvgIconError::NegativeDimension { attr: attr.to_owned(), value: raw.to_owned() });
    }
    Ok(val)
}

fn parse_paint(attr: &str, raw: &str) -> Result<PaintKind, SvgIconError> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "none" | "transparent") {
        return Ok(PaintKind::None);
    }
    if let Some(inner) = lower.strip_prefix("var(").and_then(|s| s.strip_suffix(')')) {
        let var_name = inner.split(',').next().map_or("", str::trim);
        return match var_name {
            "--cb-primary" => Ok(PaintKind::Slot(PaintSlot::Primary)),
            "--cb-secondary" => Ok(PaintKind::Slot(PaintSlot::Secondary)),
            "--cb-muted" => Ok(PaintKind::Slot(PaintSlot::Muted)),
            "--cb-brand-1" => Ok(PaintKind::Slot(PaintSlot::Brand(0))),
            "--cb-brand-2" => Ok(PaintKind::Slot(PaintSlot::Brand(1))),
            "--cb-brand-3" => Ok(PaintKind::Slot(PaintSlot::Brand(2))),
            "--cb-brand-4" => Ok(PaintKind::Slot(PaintSlot::Brand(3))),
            "--cb-brand-5" => Ok(PaintKind::Slot(PaintSlot::Brand(4))),
            _ => Err(SvgIconError::InvalidPaint { attr: attr.to_owned(), value: raw.to_owned() }),
        };
    }
    if matches!(lower.as_str(), "currentcolor" | "inherit" | "black" | "white" | "red" | "green" | "blue" | "gray" | "grey") {
        return Ok(PaintKind::Slot(PaintSlot::Primary));
    }
    if let Some(hex) = lower.strip_prefix('#') {
        if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(PaintKind::Slot(PaintSlot::Primary));
        }
        return Err(SvgIconError::InvalidPaint { attr: attr.to_owned(), value: raw.to_owned() });
    }
    if (lower.starts_with("rgb(") || lower.starts_with("rgba(")) && lower.ends_with(')') {
        return Ok(PaintKind::Slot(PaintSlot::Primary));
    }
    Err(SvgIconError::InvalidPaint { attr: attr.to_owned(), value: raw.to_owned() })
}

fn parse_dasharray(raw: &str) -> Result<Vec<f64>, SvgIconError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    let mut dashes = Vec::new();
    for tok in trimmed.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|s| !s.is_empty()) {
        if dashes.len() >= MAX_DASH_SEGMENTS {
            return Err(SvgIconError::InvalidNumber { attr: String::from("stroke-dasharray"), value: raw.to_owned() });
        }
        let v = parse_non_negative_number("stroke-dasharray", tok)?;
        dashes.push(v);
    }
    if dashes.iter().all(|&v| v <= 0.0) {
        return Ok(Vec::new());
    }
    Ok(dashes)
}

fn parse_linecap(raw: &str) -> Result<LineCap, SvgIconError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "butt" => Ok(LineCap::Butt),
        "round" => Ok(LineCap::Round),
        "square" => Ok(LineCap::Square),
        _ => Err(SvgIconError::InvalidLineCap { value: raw.to_owned() }),
    }
}

fn parse_linejoin(raw: &str) -> Result<LineJoin, SvgIconError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "miter" => Ok(LineJoin::Miter),
        "round" => Ok(LineJoin::Round),
        "bevel" => Ok(LineJoin::Bevel),
        _ => Err(SvgIconError::InvalidLineJoin { value: raw.to_owned() }),
    }
}

fn parse_fill_rule(raw: &str) -> Result<FillRule, SvgIconError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "nonzero" => Ok(FillRule::NonZero),
        "evenodd" => Ok(FillRule::EvenOdd),
        _ => Err(SvgIconError::InvalidFillRule { value: raw.to_owned() }),
    }
}

fn parse_view_box(raw: &str) -> Result<RectPt, SvgIconError> {
    let parts: Vec<&str> = raw.split(|c: char| c.is_ascii_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
    let [p0, p1, p2, p3] = parts.as_slice() else {
        return Err(SvgIconError::InvalidViewBox { detail: format!("expected 4 numbers, got `{raw}`") });
    };
    let min_x = parse_svg_number("viewBox", p0)?;
    let min_y = parse_svg_number("viewBox", p1)?;
    let width = parse_svg_number("viewBox", p2)?;
    let height = parse_svg_number("viewBox", p3)?;
    if width < MIN_VIEWBOX_EXTENT || height < MIN_VIEWBOX_EXTENT {
        return Err(SvgIconError::InvalidViewBox { detail: format!("viewBox extent must be positive (`{raw}`)") });
    }
    Ok(RectPt { x: min_x, y: min_y, width, height })
}

fn collect_attrs(start: &BytesStart<'_>) -> Result<Vec<(String, String)>, SvgIconError> {
    let mut attrs = Vec::new();
    for attr_res in start.attributes() {
        let attr = attr_res.map_err(|e| SvgIconError::XmlSyntax { detail: e.to_string() })?;
        let key = attr.key.local_name().as_ref().to_owned();
        let val = attr.normalized_value(XmlVersion::Implicit1_0).map_err(|e| SvgIconError::XmlSyntax { detail: e.to_string() })?.into_owned();
        attrs.push((key, val));
    }
    Ok(attrs)
}

fn apply_presentation_pair(state: &mut PresentationState, key: &str, val: &str) -> Result<(), SvgIconError> {
    match key {
        "fill" => state.fill = parse_paint("fill", val)?,
        "fill-rule" => state.fill_rule = parse_fill_rule(val)?,
        "fill-opacity" => state.fill_opacity = parse_non_negative_number("fill-opacity", val)?.clamp_or_lo(0.0, 1.0),
        "stroke" => state.stroke = parse_paint("stroke", val)?,
        "stroke-width" => state.stroke_width = parse_non_negative_number("stroke-width", val)?,
        "stroke-linecap" => state.stroke_cap = parse_linecap(val)?,
        "stroke-linejoin" => state.stroke_join = parse_linejoin(val)?,
        "stroke-miterlimit" => {
            let ml = parse_non_negative_number("stroke-miterlimit", val)?;
            if ml < 1.0 {
                return Err(SvgIconError::InvalidNumber { attr: String::from("stroke-miterlimit"), value: val.to_owned() });
            }
            state.stroke_miter_limit = ml;
        }
        "stroke-opacity" => state.stroke_opacity = parse_non_negative_number("stroke-opacity", val)?.clamp_or_lo(0.0, 1.0),
        "stroke-dasharray" => state.stroke_dasharray = parse_dasharray(val)?,
        "opacity" => state.opacity = parse_non_negative_number("opacity", val)?.clamp_or_lo(0.0, 1.0),
        _ => {}
    }
    Ok(())
}

fn apply_presentation_attrs(parent: PresentationState, attrs: &[(String, String)]) -> Result<PresentationState, SvgIconError> {
    let mut state = parent;
    for (k, v) in attrs {
        if k == "style" {
            for decl in v.split(';') {
                let trimmed = decl.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some((sk, sv)) = trimmed.split_once(':') {
                    apply_presentation_pair(&mut state, sk.trim(), sv.trim())?;
                }
            }
        } else {
            apply_presentation_pair(&mut state, k.as_str(), v.as_str())?;
        }
    }
    Ok(state)
}

fn attr_value<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn validate_path(path: &Path2D) -> Result<(), SvgIconError> {
    if path.commands.len() > MAX_PATH_ELEMENTS {
        return Err(SvgIconError::TooManyPathElements { count: path.commands.len(), max_elements: MAX_PATH_ELEMENTS });
    }
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                let _ = validate_coord(p.x)?;
                let _ = validate_coord(p.y)?;
            }
            PathCmd::QuadTo { control, to } => {
                let _ = (validate_coord(control.x)?, validate_coord(control.y)?, validate_coord(to.x)?, validate_coord(to.y)?);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                let _ = (
                    validate_coord(c1.x)?,
                    validate_coord(c1.y)?,
                    validate_coord(c2.x)?,
                    validate_coord(c2.y)?,
                    validate_coord(to.x)?,
                    validate_coord(to.y)?,
                );
            }
            PathCmd::Close => {}
        }
    }
    Ok(())
}

fn parse_points_list(raw: &str) -> Result<Vec<PointPt>, SvgIconError> {
    let tokens: Vec<&str> = raw.split(|c: char| c.is_ascii_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
    if !tokens.len().is_multiple_of(2) {
        return Err(SvgIconError::InvalidPoints { detail: format!("odd coordinate count in `{raw}`") });
    }
    let mut pts = Vec::with_capacity(tokens.len() / 2);
    for &[raw_x, raw_y] in tokens.as_chunks::<2>().0 {
        let x = parse_svg_number("points", raw_x)?;
        let y = parse_svg_number("points", raw_y)?;
        pts.push(PointPt::new(x, y));
    }
    Ok(pts)
}

fn ellipse_path(cx: f64, cy: f64, rx: f64, ry: f64) -> Path2D {
    let kx = rx * CIRCLE_KAPPA;
    let ky = ry * CIRCLE_KAPPA;
    Path2D {
        commands: vec![
            PathCmd::MoveTo(PointPt::new(cx + rx, cy)),
            PathCmd::CubicTo { c1: PointPt::new(cx + rx, cy + ky), c2: PointPt::new(cx + kx, cy + ry), to: PointPt::new(cx, cy + ry) },
            PathCmd::CubicTo { c1: PointPt::new(cx - kx, cy + ry), c2: PointPt::new(cx - rx, cy + ky), to: PointPt::new(cx - rx, cy) },
            PathCmd::CubicTo { c1: PointPt::new(cx - rx, cy - ky), c2: PointPt::new(cx - kx, cy - ry), to: PointPt::new(cx, cy - ry) },
            PathCmd::CubicTo { c1: PointPt::new(cx + kx, cy - ry), c2: PointPt::new(cx + rx, cy - ky), to: PointPt::new(cx + rx, cy) },
            PathCmd::Close,
        ],
    }
}

fn build_rounded_rect_path(x: f64, y: f64, w: f64, h: f64, rx: f64, ry: f64) -> Path2D {
    if rx <= 1e-9 || ry <= 1e-9 {
        return Path2D::rect(RectPt::new(x, y, w, h));
    }
    let kx = rx * CIRCLE_KAPPA;
    let ky = ry * CIRCLE_KAPPA;
    let p0 = PointPt::new(x + rx, y);
    let p1 = PointPt::new(x + w - rx, y);
    let p2 = PointPt::new(x + w, y + ry);
    let p3 = PointPt::new(x + w, y + h - ry);
    let p4 = PointPt::new(x + w - rx, y + h);
    let p5 = PointPt::new(x + rx, y + h);
    let p6 = PointPt::new(x, y + h - ry);
    let p7 = PointPt::new(x, y + ry);

    let mut commands = Vec::with_capacity(10);
    commands.push(PathCmd::MoveTo(p0));
    if (p1.x - p0.x).abs() > 1e-9 {
        commands.push(PathCmd::LineTo(p1));
    }
    commands.push(PathCmd::CubicTo { c1: PointPt::new(p1.x + kx, p1.y), c2: PointPt::new(p2.x, p2.y - ky), to: p2 });
    if (p3.y - p2.y).abs() > 1e-9 {
        commands.push(PathCmd::LineTo(p3));
    }
    commands.push(PathCmd::CubicTo { c1: PointPt::new(p3.x, p3.y + ky), c2: PointPt::new(p4.x + kx, p4.y), to: p4 });
    if (p5.x - p4.x).abs() > 1e-9 {
        commands.push(PathCmd::LineTo(p5));
    }
    commands.push(PathCmd::CubicTo { c1: PointPt::new(p5.x - kx, p5.y), c2: PointPt::new(p6.x, p6.y + ky), to: p6 });
    if (p7.y - p6.y).abs() > 1e-9 {
        commands.push(PathCmd::LineTo(p7));
    }
    commands.push(PathCmd::CubicTo { c1: PointPt::new(p7.x, p7.y - ky), c2: PointPt::new(p0.x - kx, p0.y), to: p0 });
    commands.push(PathCmd::Close);
    Path2D { commands }
}

struct SvgPathParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    cur_x: f64,
    cur_y: f64,
    start_x: f64,
    start_y: f64,
    last_cubic_ctrl: Option<(f64, f64)>,
    last_quad_ctrl: Option<(f64, f64)>,
    commands: Vec<PathCmd>,
}

impl<'a> SvgPathParser<'a> {
    fn new(d: &'a str) -> Self {
        Self {
            bytes: d.as_bytes(),
            pos: 0,
            cur_x: 0.0,
            cur_y: 0.0,
            start_x: 0.0,
            start_y: 0.0,
            last_cubic_ctrl: None,
            last_quad_ctrl: None,
            commands: Vec::new(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n' | 0x0C)) {
            self.pos += 1;
        }
    }

    fn skip_wsp_comma(&mut self) {
        self.skip_ws();
        if self.peek() == Some(b',') {
            self.pos += 1;
            self.skip_ws();
        }
    }

    fn has_more_coords(&mut self) -> Result<bool, SvgIconError> {
        let saved = self.pos;
        self.skip_ws();
        let saw_comma = if self.peek() == Some(b',') {
            self.pos += 1;
            self.skip_ws();
            true
        } else {
            false
        };
        if matches!(self.peek(), Some(b'0'..=b'9' | b'+' | b'-' | b'.')) {
            return Ok(true);
        }
        if saw_comma {
            return Err(SvgIconError::InvalidPathData { detail: String::from("trailing or unexpected comma in path data") });
        }
        self.pos = saved;
        Ok(false)
    }

    fn next_number(&mut self) -> Result<f64, SvgIconError> {
        self.skip_ws();
        let start = self.pos;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.pos += 1;
        }
        let int_start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        let has_int = self.pos > int_start;
        let mut has_frac = false;
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            has_frac = self.pos > frac_start;
        }
        if !has_int && !has_frac {
            return Err(SvgIconError::InvalidPathData { detail: format!("expected numeric coordinate at byte {start}") });
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(SvgIconError::InvalidPathData { detail: format!("malformed exponent in path number at byte {start}") });
            }
        }
        let raw_slice = self.bytes.get(start..self.pos).unwrap_or_default();
        let raw = std::str::from_utf8(raw_slice).map_err(|_| SvgIconError::InvalidPathData { detail: String::from("invalid UTF-8 in path") })?;
        let val: f64 = raw.parse().map_err(|_| SvgIconError::InvalidPathData { detail: format!("invalid path number `{raw}`") })?;
        if !val.is_finite() {
            return Err(SvgIconError::NonFiniteGeometry);
        }
        Ok(val)
    }

    fn next_coord_sep(&mut self) -> Result<f64, SvgIconError> {
        self.skip_wsp_comma();
        self.next_number()
    }

    fn next_flag(&mut self) -> Result<bool, SvgIconError> {
        self.skip_wsp_comma();
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                Ok(false)
            }
            Some(b'1') => {
                self.pos += 1;
                Ok(true)
            }
            _ => Err(SvgIconError::InvalidPathData { detail: format!("expected SVG arc flag `0` or `1` at byte {}", self.pos) }),
        }
    }

    fn push_cmd(&mut self, cmd: PathCmd) -> Result<(), SvgIconError> {
        if self.commands.len() >= MAX_PATH_ELEMENTS {
            return Err(SvgIconError::TooManyPathElements { count: self.commands.len() + 1, max_elements: MAX_PATH_ELEMENTS });
        }
        self.commands.push(cmd);
        Ok(())
    }

    /// Convert an SVG 1.1 Appendix F.6.5 elliptical arc endpoint parameterization into cubic
    /// Bezier segments (following F.6.5 / F.6.6 center parameterization and <= pi/2 splitting).
    #[allow(clippy::too_many_arguments)]
    fn push_svg_arc(&mut self, rx_in: f64, ry_in: f64, x_rot_deg: f64, large_arc: bool, sweep: bool, x2: f64, y2: f64) -> Result<(), SvgIconError> {
        let x1 = self.cur_x;
        let y1 = self.cur_y;
        let _ = (
            validate_coord(x1)?,
            validate_coord(y1)?,
            validate_coord(rx_in)?,
            validate_coord(ry_in)?,
            validate_coord(x_rot_deg)?,
            validate_coord(x2)?,
            validate_coord(y2)?,
        );
        if (x1 - x2).abs() <= 1e-12 && (y1 - y2).abs() <= 1e-12 {
            return Ok(());
        }
        let mut rx = rx_in.abs();
        let mut ry = ry_in.abs();
        if rx <= 1e-12 || ry <= 1e-12 {
            return self.push_cmd(PathCmd::LineTo(PointPt::new(x2, y2)));
        }

        let phi = (x_rot_deg % 360.0).to_radians();
        let (sin_phi, cos_phi) = phi.sin_cos();
        let dx2 = (x1 - x2) * 0.5;
        let dy2 = (y1 - y2) * 0.5;
        let x1p = cos_phi * dx2 + sin_phi * dy2;
        let y1p = -sin_phi * dx2 + cos_phi * dy2;

        let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
        if !lambda.is_finite() {
            return Err(SvgIconError::NonFiniteGeometry);
        }
        if lambda > 1.0 {
            let scale = lambda.sqrt();
            rx *= scale;
            ry *= scale;
        }

        let rx_sq = rx * rx;
        let ry_sq = ry * ry;
        let x1p_sq = x1p * x1p;
        let y1p_sq = y1p * y1p;
        let den = rx_sq * y1p_sq + ry_sq * x1p_sq;
        if !den.is_finite() || den <= 1e-24 {
            return self.push_cmd(PathCmd::LineTo(PointPt::new(x2, y2)));
        }
        let num = (rx_sq * ry_sq - den).max(0.0);
        let sign = if large_arc == sweep { -1.0 } else { 1.0 };
        let factor = sign * (num / den).sqrt();
        let cxp = factor * (rx * y1p / ry);
        let cyp = -factor * (ry * x1p / rx);

        let cx = cos_phi * cxp - sin_phi * cyp + (x1 + x2) * 0.5;
        let cy = sin_phi * cxp + cos_phi * cyp + (y1 + y2) * 0.5;

        let ux = (x1p - cxp) / rx;
        let uy = (y1p - cyp) / ry;
        let vx = (-x1p - cxp) / rx;
        let vy = (-y1p - cyp) / ry;

        let theta1 = uy.atan2(ux);
        let mut dtheta = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        if !sweep && dtheta > 0.0 {
            dtheta -= std::f64::consts::TAU;
        } else if sweep && dtheta < 0.0 {
            dtheta += std::f64::consts::TAU;
        }

        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let segs = ((dtheta.abs() / std::f64::consts::FRAC_PI_2).ceil() as usize).clamp_or_lo(1, 8);
        #[allow(clippy::cast_precision_loss)]
        let delta = dtheta / (segs as f64);
        let alpha = (4.0 / 3.0) * (delta * 0.25).tan();

        let map_unit = |qx: f64, qy: f64| -> PointPt {
            PointPt::new(cx + cos_phi * (rx * qx) - sin_phi * (ry * qy), cy + sin_phi * (rx * qx) + cos_phi * (ry * qy))
        };

        for i in 0..segs {
            #[allow(clippy::cast_precision_loss)]
            let t0 = theta1 + (i as f64) * delta;
            let t1 = t0 + delta;
            let (s0, c0) = t0.sin_cos();
            let (s1, c1) = t1.sin_cos();
            let c1_pt = map_unit(c0 - alpha * s0, s0 + alpha * c0);
            let c2_pt = map_unit(c1 + alpha * s1, s1 - alpha * c1);
            let to = if i + 1 == segs { PointPt::new(x2, y2) } else { map_unit(c1, s1) };
            self.push_cmd(PathCmd::CubicTo { c1: c1_pt, c2: c2_pt, to })?;
        }
        Ok(())
    }

    fn parse(mut self) -> Result<Path2D, SvgIconError> {
        self.skip_ws();
        if self.pos >= self.bytes.len() {
            return Ok(Path2D::new());
        }
        if !matches!(self.peek(), Some(b'M' | b'm')) {
            return Err(SvgIconError::InvalidPathData { detail: String::from("SVG path data must start with `M` or `m`") });
        }

        loop {
            self.skip_ws();
            let Some(cmd) = self.peek() else { break };
            self.pos += 1;
            match cmd {
                b'M' | b'm' => {
                    let rel = cmd == b'm';
                    let mut x = self.next_number()?;
                    let mut y = self.next_coord_sep()?;
                    if rel {
                        x += self.cur_x;
                        y += self.cur_y;
                    }
                    self.cur_x = x;
                    self.cur_y = y;
                    self.start_x = x;
                    self.start_y = y;
                    self.last_cubic_ctrl = None;
                    self.last_quad_ctrl = None;
                    self.push_cmd(PathCmd::MoveTo(PointPt::new(x, y)))?;
                    while self.has_more_coords()? {
                        let mut lx = self.next_number()?;
                        let mut ly = self.next_coord_sep()?;
                        if rel {
                            lx += self.cur_x;
                            ly += self.cur_y;
                        }
                        self.cur_x = lx;
                        self.cur_y = ly;
                        self.push_cmd(PathCmd::LineTo(PointPt::new(lx, ly)))?;
                    }
                }
                b'L' | b'l' => {
                    let rel = cmd == b'l';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut x = self.next_number()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.cur_x = x;
                        self.cur_y = y;
                        self.last_cubic_ctrl = None;
                        self.last_quad_ctrl = None;
                        self.push_cmd(PathCmd::LineTo(PointPt::new(x, y)))?;
                    }
                }
                b'H' | b'h' => {
                    let rel = cmd == b'h';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut x = self.next_number()?;
                        if rel {
                            x += self.cur_x;
                        }
                        self.cur_x = x;
                        self.last_cubic_ctrl = None;
                        self.last_quad_ctrl = None;
                        self.push_cmd(PathCmd::LineTo(PointPt::new(x, self.cur_y)))?;
                    }
                }
                b'V' | b'v' => {
                    let rel = cmd == b'v';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut y = self.next_number()?;
                        if rel {
                            y += self.cur_y;
                        }
                        self.cur_y = y;
                        self.last_cubic_ctrl = None;
                        self.last_quad_ctrl = None;
                        self.push_cmd(PathCmd::LineTo(PointPt::new(self.cur_x, y)))?;
                    }
                }
                b'C' | b'c' => {
                    let rel = cmd == b'c';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut x1 = self.next_number()?;
                        let mut y1 = self.next_coord_sep()?;
                        let mut x2 = self.next_coord_sep()?;
                        let mut y2 = self.next_coord_sep()?;
                        let mut x = self.next_coord_sep()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x1 += self.cur_x;
                            y1 += self.cur_y;
                            x2 += self.cur_x;
                            y2 += self.cur_y;
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.last_cubic_ctrl = Some((x2, y2));
                        self.last_quad_ctrl = None;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.push_cmd(PathCmd::CubicTo { c1: PointPt::new(x1, y1), c2: PointPt::new(x2, y2), to: PointPt::new(x, y) })?;
                    }
                }
                b'S' | b's' => {
                    let rel = cmd == b's';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let (x1, y1) = match self.last_cubic_ctrl {
                            Some((cx, cy)) => (2.0 * self.cur_x - cx, 2.0 * self.cur_y - cy),
                            None => (self.cur_x, self.cur_y),
                        };
                        let mut x2 = self.next_number()?;
                        let mut y2 = self.next_coord_sep()?;
                        let mut x = self.next_coord_sep()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x2 += self.cur_x;
                            y2 += self.cur_y;
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.last_cubic_ctrl = Some((x2, y2));
                        self.last_quad_ctrl = None;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.push_cmd(PathCmd::CubicTo { c1: PointPt::new(x1, y1), c2: PointPt::new(x2, y2), to: PointPt::new(x, y) })?;
                    }
                }
                b'Q' | b'q' => {
                    let rel = cmd == b'q';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let mut x1 = self.next_number()?;
                        let mut y1 = self.next_coord_sep()?;
                        let mut x = self.next_coord_sep()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x1 += self.cur_x;
                            y1 += self.cur_y;
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.last_quad_ctrl = Some((x1, y1));
                        self.last_cubic_ctrl = None;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.push_cmd(PathCmd::QuadTo { control: PointPt::new(x1, y1), to: PointPt::new(x, y) })?;
                    }
                }
                b'T' | b't' => {
                    let rel = cmd == b't';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let (x1, y1) = match self.last_quad_ctrl {
                            Some((cx, cy)) => (2.0 * self.cur_x - cx, 2.0 * self.cur_y - cy),
                            None => (self.cur_x, self.cur_y),
                        };
                        let mut x = self.next_number()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.last_quad_ctrl = Some((x1, y1));
                        self.last_cubic_ctrl = None;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.push_cmd(PathCmd::QuadTo { control: PointPt::new(x1, y1), to: PointPt::new(x, y) })?;
                    }
                }
                b'A' | b'a' => {
                    let rel = cmd == b'a';
                    let mut first = true;
                    while first || self.has_more_coords()? {
                        first = false;
                        let rx = self.next_number()?;
                        let ry = self.next_coord_sep()?;
                        let x_rot = self.next_coord_sep()?;
                        let large_arc = self.next_flag()?;
                        let sweep = self.next_flag()?;
                        let mut x = self.next_coord_sep()?;
                        let mut y = self.next_coord_sep()?;
                        if rel {
                            x += self.cur_x;
                            y += self.cur_y;
                        }
                        self.push_svg_arc(rx, ry, x_rot, large_arc, sweep, x, y)?;
                        self.cur_x = x;
                        self.cur_y = y;
                        self.last_cubic_ctrl = None;
                        self.last_quad_ctrl = None;
                    }
                }
                b'Z' | b'z' => {
                    self.push_cmd(PathCmd::Close)?;
                    self.cur_x = self.start_x;
                    self.cur_y = self.start_y;
                    self.last_cubic_ctrl = None;
                    self.last_quad_ctrl = None;
                }
                other => {
                    return Err(SvgIconError::InvalidPathData { detail: format!("unexpected SVG path token `{}`", other as char) });
                }
            }
        }
        Ok(Path2D { commands: self.commands })
    }
}

fn parse_svg_path_data(d: &str) -> Result<Path2D, SvgIconError> {
    SvgPathParser::new(d).parse()
}

fn shape_to_path(tag: &str, attrs: &[(String, String)]) -> Result<Option<(Path2D, bool)>, SvgIconError> {
    match tag {
        "path" => {
            let d = attr_value(attrs, "d").ok_or_else(|| SvgIconError::InvalidPathData { detail: String::from("missing `d` attribute") })?;
            let path = parse_svg_path_data(d)?;
            validate_path(&path)?;
            Ok((!path.is_empty()).then_some((path, true)))
        }
        "circle" => {
            let cx = attr_value(attrs, "cx").map_or(Ok(0.0), |v| parse_svg_number("cx", v))?;
            let cy = attr_value(attrs, "cy").map_or(Ok(0.0), |v| parse_svg_number("cy", v))?;
            let r = attr_value(attrs, "r").map_or(Ok(0.0), |v| parse_non_negative_number("r", v))?;
            if r <= 0.0 {
                return Ok(None);
            }
            let path = ellipse_path(cx, cy, r, r);
            validate_path(&path)?;
            Ok(Some((path, true)))
        }
        "ellipse" => {
            let cx = attr_value(attrs, "cx").map_or(Ok(0.0), |v| parse_svg_number("cx", v))?;
            let cy = attr_value(attrs, "cy").map_or(Ok(0.0), |v| parse_svg_number("cy", v))?;
            let rx = attr_value(attrs, "rx").map_or(Ok(0.0), |v| parse_non_negative_number("rx", v))?;
            let ry = attr_value(attrs, "ry").map_or(Ok(0.0), |v| parse_non_negative_number("ry", v))?;
            if rx <= 0.0 || ry <= 0.0 {
                return Ok(None);
            }
            let path = ellipse_path(cx, cy, rx, ry);
            validate_path(&path)?;
            Ok(Some((path, true)))
        }
        "rect" => {
            let x = attr_value(attrs, "x").map_or(Ok(0.0), |v| parse_svg_number("x", v))?;
            let y = attr_value(attrs, "y").map_or(Ok(0.0), |v| parse_svg_number("y", v))?;
            let w = attr_value(attrs, "width").map_or(Ok(0.0), |v| parse_non_negative_number("width", v))?;
            let h = attr_value(attrs, "height").map_or(Ok(0.0), |v| parse_non_negative_number("height", v))?;
            if w <= 0.0 || h <= 0.0 {
                return Ok(None);
            }
            let rx_opt = attr_value(attrs, "rx").map(|v| parse_non_negative_number("rx", v)).transpose()?;
            let ry_opt = attr_value(attrs, "ry").map(|v| parse_non_negative_number("ry", v)).transpose()?;
            let (raw_rx, raw_ry) = match (rx_opt, ry_opt) {
                (None, None) => (0.0, 0.0),
                (Some(rx), None) => (rx, rx),
                (None, Some(ry)) => (ry, ry),
                (Some(rx), Some(ry)) => (rx, ry),
            };
            let path = build_rounded_rect_path(x, y, w, h, raw_rx.min(w * 0.5), raw_ry.min(h * 0.5));
            validate_path(&path)?;
            Ok(Some((path, true)))
        }
        "line" => {
            let x1 = attr_value(attrs, "x1").map_or(Ok(0.0), |v| parse_svg_number("x1", v))?;
            let y1 = attr_value(attrs, "y1").map_or(Ok(0.0), |v| parse_svg_number("y1", v))?;
            let x2 = attr_value(attrs, "x2").map_or(Ok(0.0), |v| parse_svg_number("x2", v))?;
            let y2 = attr_value(attrs, "y2").map_or(Ok(0.0), |v| parse_svg_number("y2", v))?;
            let path = Path2D::line(PointPt::new(x1, y1), PointPt::new(x2, y2));
            validate_path(&path)?;
            Ok(Some((path, false)))
        }
        "polyline" | "polygon" => {
            let raw =
                attr_value(attrs, "points").ok_or_else(|| SvgIconError::InvalidPoints { detail: String::from("missing `points` attribute") })?;
            let pts = parse_points_list(raw)?;
            let Some(&first) = pts.first() else {
                return Ok(None);
            };
            let mut commands = Vec::with_capacity(pts.len() + usize::from(tag == "polygon"));
            commands.push(PathCmd::MoveTo(first));
            for &pt in pts.get(1..).unwrap_or_default() {
                commands.push(PathCmd::LineTo(pt));
            }
            if tag == "polygon" {
                commands.push(PathCmd::Close);
            }
            let path = Path2D { commands };
            validate_path(&path)?;
            Ok(Some((path, true)))
        }
        _ => Err(SvgIconError::UnsupportedElement { tag: tag.to_owned() }),
    }
}

fn resolve_svg_view_box(attrs: &[(String, String)]) -> Result<RectPt, SvgIconError> {
    if let Some(vb_raw) = attr_value(attrs, "viewBox") {
        return parse_view_box(vb_raw);
    }
    if let (Some(w_raw), Some(h_raw)) = (attr_value(attrs, "width"), attr_value(attrs, "height")) {
        let w = parse_non_negative_number("width", w_raw)?;
        let h = parse_non_negative_number("height", h_raw)?;
        if w >= MIN_VIEWBOX_EXTENT && h >= MIN_VIEWBOX_EXTENT {
            return Ok(RectPt { x: 0.0, y: 0.0, width: w, height: h });
        }
    }
    Err(SvgIconError::InvalidViewBox { detail: String::from("missing `viewBox` (and positive numeric `width`/`height`)") })
}

struct SvgParseTracker {
    style_stack: Vec<PresentationState>,
    commands: Vec<SvgDrawCommand>,
    element_count: usize,
    total_path_elements: usize,
    ignored_depth: usize,
    view_box: Option<RectPt>,
    saw_root_svg: bool,
    root_closed: bool,
}

impl SvgParseTracker {
    fn new() -> Self {
        Self {
            style_stack: Vec::new(),
            commands: Vec::new(),
            element_count: 0,
            total_path_elements: 0,
            ignored_depth: 0,
            view_box: None,
            saw_root_svg: false,
            root_closed: false,
        }
    }

    fn count_element(&mut self) -> Result<(), SvgIconError> {
        self.element_count += 1;
        if self.element_count > MAX_SVG_ELEMENTS {
            return Err(SvgIconError::TooManyElements { count: self.element_count, max_elements: MAX_SVG_ELEMENTS });
        }
        Ok(())
    }

    fn push_style(&mut self, state: PresentationState) -> Result<(), SvgIconError> {
        if self.style_stack.len() >= MAX_SVG_DEPTH {
            return Err(SvgIconError::TooDeep { depth: self.style_stack.len() + 1, max_depth: MAX_SVG_DEPTH });
        }
        self.style_stack.push(state);
        Ok(())
    }

    fn handle_start(&mut self, start: &BytesStart<'_>, is_empty: bool) -> Result<(), SvgIconError> {
        self.count_element()?;
        let tag = start.local_name().as_ref().to_owned();
        if self.ignored_depth > 0 {
            if !is_empty {
                self.ignored_depth += 1;
            }
            return Ok(());
        }
        let attrs = collect_attrs(start)?;
        if !self.saw_root_svg {
            if tag != "svg" {
                return Err(SvgIconError::MissingRootSvg);
            }
            self.saw_root_svg = true;
            self.view_box = Some(resolve_svg_view_box(&attrs)?);
            let root_style = apply_presentation_attrs(PresentationState::default(), &attrs)?;
            if !is_empty {
                self.push_style(root_style)?;
            } else {
                self.root_closed = true;
            }
            return Ok(());
        }
        if self.root_closed {
            return Err(SvgIconError::XmlSyntax { detail: String::from("unexpected element after </svg>") });
        }
        match tag.as_str() {
            "title" | "desc" | "metadata" => {
                if !is_empty {
                    self.ignored_depth = 1;
                }
                Ok(())
            }
            "g" => {
                let parent = self.style_stack.last().cloned().unwrap_or_default();
                let next = apply_presentation_attrs(parent, &attrs)?;
                if !is_empty {
                    self.push_style(next)?;
                }
                Ok(())
            }
            "svg" => Err(SvgIconError::UnsupportedElement { tag }),
            _ => {
                let parent = self.style_stack.last().cloned().unwrap_or_default();
                let style = apply_presentation_attrs(parent, &attrs)?;
                if !is_empty {
                    self.push_style(style.clone())?;
                }
                if let Some((path, can_fill)) = shape_to_path(tag.as_str(), &attrs)? {
                    let fill = if can_fill { style.resolve_fill() } else { None };
                    let stroke = style.resolve_stroke();
                    // Skip invisible elements such as the base set's `<rect width="256" height="256" fill="none"/>`.
                    if fill.is_some() || stroke.is_some() {
                        self.total_path_elements = self.total_path_elements.saturating_add(path.commands.len());
                        if self.total_path_elements > MAX_PATH_ELEMENTS {
                            return Err(SvgIconError::TooManyPathElements { count: self.total_path_elements, max_elements: MAX_PATH_ELEMENTS });
                        }
                        self.commands.push(SvgDrawCommand { path, fill, stroke });
                    }
                }
                Ok(())
            }
        }
    }

    fn handle_end(&mut self, tag: &str) -> Result<(), SvgIconError> {
        if self.ignored_depth > 0 {
            self.ignored_depth -= 1;
            return Ok(());
        }
        let _ = self.style_stack.pop();
        if tag == "svg" {
            self.root_closed = true;
        }
        Ok(())
    }
}

/// Parse an SVG icon document into bounded [`Path2D`] draw commands.
///
/// Supports `<svg>`, `<g>`, `<title>`, `<desc>`, `<metadata>`, and shape elements
/// `path`, `circle`, `ellipse`, `rect` (`rx`/`ry`), `line`, `polyline`, and `polygon`,
/// with `fill`, `stroke`, `stroke-width`, `stroke-linecap`, `stroke-linejoin`, `fill-rule`,
/// and any positive `viewBox`. Invisible elements (`fill="none"` with no stroke) are skipped.
///
/// # Errors
/// Returns a typed [`SvgIconError`] on empty, oversized, deeply nested, unsupported, or
/// malformed SVG input without panicking.
pub fn parse_svg_icon(svg: &str) -> Result<ParsedSvgIcon, SvgIconError> {
    if svg.len() > MAX_SVG_BYTES {
        return Err(SvgIconError::InputTooLarge { bytes: svg.len(), max_bytes: MAX_SVG_BYTES });
    }
    if svg.trim().is_empty() {
        return Err(SvgIconError::EmptyInput);
    }

    let mut reader = Reader::from_str(svg);
    reader.config_mut().trim_text(true);
    let mut tracker = SvgParseTracker::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(start)) => tracker.handle_start(&start, false)?,
            Ok(Event::Empty(start)) => tracker.handle_start(&start, true)?,
            Ok(Event::End(end)) => {
                let local = end.local_name();
                let tag: &str = local.as_ref();
                tracker.handle_end(tag)?;
            }
            Ok(Event::DocType(_)) => {
                return Err(SvgIconError::XmlSyntax { detail: String::from("<!DOCTYPE> is not allowed in icon SVGs") });
            }
            Ok(Event::Eof) => break,
            Ok(Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::Text(_) | Event::CData(_)) => {}
            Ok(Event::GeneralRef(_)) => {
                return Err(SvgIconError::XmlSyntax { detail: String::from("unexpected XML entity reference") });
            }
            Err(err) => return Err(SvgIconError::XmlSyntax { detail: err.to_string() }),
        }
    }

    if !tracker.saw_root_svg || !tracker.root_closed {
        return Err(if tracker.saw_root_svg {
            SvgIconError::XmlSyntax { detail: String::from("unclosed <svg> root element") }
        } else {
            SvgIconError::MissingRootSvg
        });
    }
    let view_box = tracker.view_box.ok_or(SvgIconError::MissingRootSvg)?;
    Ok(ParsedSvgIcon { view_box, commands: tracker.commands })
}

/// Rasterize a [`ParsedSvgIcon`] as an alpha-mask [`ColorImage`] at exact physical pixel
/// dimensions `(phys_w, phys_h)`.
///
/// Pixels are premultiplied white (`[a, a, a, a]`) so `egui::Painter::image` applies any single
/// token tint cleanly without color-channel fringing. Shapes referencing `PaintSlot::Muted`
/// automatically dim to 50% alpha so structural scaffolding (axes, guides) recedes cleanly even
/// under single-token tinting.
///
/// # Errors
/// Returns [`SvgIconError`] when pixel dimensions are zero/oversized or stroke geometry exceeds
/// safe bounds.
pub fn rasterize_svg_icon(parsed: &ParsedSvgIcon, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    rasterize_svg_icon_inner(parsed, None, phys_w, phys_h)
}

/// Rasterize a [`ParsedSvgIcon`] into a premultiplied RGBA [`ColorImage`] resolving semantic
/// [`PaintSlot`]s against `palette` at exact physical pixel dimensions `(phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] when pixel dimensions are zero/oversized or stroke geometry exceeds
/// safe bounds.
pub fn rasterize_svg_icon_colored(parsed: &ParsedSvgIcon, palette: IconPalette, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    rasterize_svg_icon_inner(parsed, Some(palette), phys_w, phys_h)
}

fn transform_point(pt: PointPt, vb: RectPt, scale: f64, tx: f64, ty: f64) -> PointPt {
    PointPt::new((pt.x - vb.x) * scale + tx, (pt.y - vb.y) * scale + ty)
}

fn transform_path(path: &Path2D, vb: RectPt, scale: f64, tx: f64, ty: f64) -> Path2D {
    let mut commands = Vec::with_capacity(path.commands.len());
    for cmd in &path.commands {
        let mapped = match *cmd {
            PathCmd::MoveTo(p) => PathCmd::MoveTo(transform_point(p, vb, scale, tx, ty)),
            PathCmd::LineTo(p) => PathCmd::LineTo(transform_point(p, vb, scale, tx, ty)),
            PathCmd::QuadTo { control, to } => {
                PathCmd::QuadTo { control: transform_point(control, vb, scale, tx, ty), to: transform_point(to, vb, scale, tx, ty) }
            }
            PathCmd::CubicTo { c1, c2, to } => PathCmd::CubicTo {
                c1: transform_point(c1, vb, scale, tx, ty),
                c2: transform_point(c2, vb, scale, tx, ty),
                to: transform_point(to, vb, scale, tx, ty),
            },
            PathCmd::Close => PathCmd::Close,
        };
        commands.push(mapped);
    }
    Path2D { commands }
}

fn map_dasharray(dash_pattern: &[f64], stroke_width: f64) -> LineDashStyle {
    let Some(&first) = dash_pattern.first() else {
        return LineDashStyle::Solid;
    };
    if first <= 0.0 {
        return LineDashStyle::Solid;
    }
    let ratio = if stroke_width > 0.0 { first / stroke_width } else { first };
    if dash_pattern.len() >= 4 {
        if dash_pattern.len() >= 6 { LineDashStyle::DashDotDot } else { LineDashStyle::DashDot }
    } else if ratio <= 1.2 {
        LineDashStyle::Dotted
    } else if ratio >= 5.5 {
        LineDashStyle::LongDash
    } else {
        LineDashStyle::Dashed
    }
}

fn rasterize_svg_icon_inner(parsed: &ParsedSvgIcon, palette: Option<IconPalette>, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    if phys_w == 0 || phys_h == 0 || phys_w > MAX_ICON_PX || phys_h > MAX_ICON_PX {
        return Err(SvgIconError::InvalidPixelSize { width: phys_w, height: phys_h });
    }
    let vb = parsed.view_box;
    if !vb.x.is_finite()
        || !vb.y.is_finite()
        || !vb.width.is_finite()
        || !vb.height.is_finite()
        || vb.width < MIN_VIEWBOX_EXTENT
        || vb.height < MIN_VIEWBOX_EXTENT
    {
        return Err(SvgIconError::InvalidViewBox { detail: String::from("non-finite or degenerate viewBox") });
    }

    let scale_x = f64::from(phys_w) / vb.width;
    let scale_y = f64::from(phys_h) / vb.height;
    let scale = scale_x.min(scale_y);
    if !scale.is_finite() || scale <= 0.0 {
        return Err(SvgIconError::NonFiniteGeometry);
    }
    let tx = (f64::from(phys_w) - vb.width * scale) * 0.5;
    let ty = (f64::from(phys_h) - vb.height * scale) * 0.5;

    let max_stroke_px = f64::from(MAX_ICON_PX) * 4.0;
    for cmd in &parsed.commands {
        if let Some(stroke) = &cmd.stroke {
            let eff_px = stroke.width * scale;
            if !eff_px.is_finite() || eff_px > max_stroke_px {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let width_px = eff_px.min(f64::from(u32::MAX)).max(0.0) as u32;
                return Err(SvgIconError::StrokeTooWideForTarget { width_px });
            }
        }
    }

    let resolve_paint = |slot: PaintSlot, alpha: f32| -> RenderRgba {
        if let Some(pal) = palette {
            pal.color_for(slot, alpha)
        } else {
            let eff_a = if slot == PaintSlot::Muted { alpha * 0.50 } else { alpha };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let a = (eff_a.clamp_or_lo(0.0, 1.0) * 255.0).round().clamp_or_lo(0.0, 255.0) as u8;
            Rgba8::rgba(255, 255, 255, a) // design-token-exempt: white alpha mask for egui::Painter::image token tinting
        }
    };

    let mut scene = ChartScene::new("svg-icon", "icon", f64::from(phys_w), f64::from(phys_h), None);
    for cmd in &parsed.commands {
        let path = transform_path(&cmd.path, vb, scale, tx, ty);
        let fill = cmd.fill.map(|f| FillPaint::with_rule(resolve_paint(f.slot, f.alpha), f.rule));
        let stroke = cmd.stroke.as_ref().map(|s| StrokePaint {
            color: resolve_paint(s.slot, s.alpha),
            width_pt: s.width * scale,
            dash: map_dasharray(&s.dash_pattern, s.width),
            cap: s.cap,
            join: s.join,
        });
        scene.primitives.push(ScenePrimitive::Path { path, fill, stroke, clip: None });
    }

    let target = RenderTargetSpec { width_px: u32::from(phys_w), height_px: u32::from(phys_h), dpi: 72 };
    let raster = render_scene_with_options(&scene, target, RenderOptions { transparent_bg: true }).map_err(|_| SvgIconError::NonFiniteGeometry)?;

    Ok(ColorImage::from_rgba_unmultiplied([usize::from(phys_w), usize::from(phys_h)], &raster.rgba))
}

/// Parse and rasterize one registered [`IconId`] at exact physical pixel dimensions `(phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn rasterize_icon(id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    let parsed = parse_svg_icon(id.svg_source(weight))?;
    rasterize_svg_icon(&parsed, phys_w, phys_h)
}

/// Parse and rasterize one registered [`IconId`] with an explicit multi-slot [`IconPalette`].
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn rasterize_icon_colored(id: IconId, weight: IconWeight, palette: IconPalette, phys_w: u16, phys_h: u16) -> Result<ColorImage, SvgIconError> {
    let parsed = parse_svg_icon(id.svg_source(weight))?;
    rasterize_svg_icon_inner(&parsed, Some(palette), phys_w, phys_h)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum IconCacheTarget {
    Icon(IconId, IconWeight),
    Thumbnail(crate::dialogs_canvas::ThumbnailGlyphKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct IconCacheKey {
    target: IconCacheTarget,
    palette: Option<IconPalette>,
    phys_w: u16,
    phys_h: u16,
}

#[derive(Clone, Default)]
struct IconTextureCache {
    map: BTreeMap<IconCacheKey, TextureHandle>,
    lru_order: Vec<IconCacheKey>,
}

impl IconTextureCache {
    fn get(&self, key: IconCacheKey) -> Option<TextureHandle> {
        self.map.get(&key).cloned()
    }

    fn insert(&mut self, key: IconCacheKey, handle: TextureHandle) {
        if self.map.contains_key(&key) {
            self.lru_order.retain(|k| *k != key);
        } else if self.map.len() >= MAX_CACHED_ICON_TEXTURES
            && let Some(oldest) = self.lru_order.first().copied()
        {
            let _ = self.lru_order.remove(0);
            let _ = self.map.remove(&oldest);
        }
        self.lru_order.push(key);
        let _ = self.map.insert(key, handle);
    }
}

fn cached_rasterized_icon_image(key: IconCacheKey, rasterize: impl FnOnce() -> Result<ColorImage, SvgIconError>) -> Result<ColorImage, SvgIconError> {
    use curvebook_platform::sync::Mutex;
    use std::collections::HashMap;
    use std::sync::OnceLock;

    static IMAGE_CACHE: OnceLock<Mutex<HashMap<IconCacheKey, ColorImage>>> = OnceLock::new();
    let cache = IMAGE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(img) = guard.get(&key)
    {
        return Ok(img.clone());
    }
    let img = rasterize()?;
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_CACHED_ICON_TEXTURES.saturating_mul(2) {
            guard.clear();
        }
        guard.insert(key, img.clone());
    }
    Ok(img)
}

fn icon_cache_id() -> Id {
    Id::unique("curvebook-svg-icon-cache")
}

/// Return (or upload and cache) the alpha-mask [`TextureHandle`] for `(id, effective_weight, phys_w, phys_h)`
/// stored in `egui::Context` temporary storage (following [`super::brand`]'s caching pattern).
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn icon_texture(ctx: &Context, id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<TextureHandle, SvgIconError> {
    let eff_weight = id.effective_weight(weight);
    let key = IconCacheKey { target: IconCacheTarget::Icon(id, eff_weight), palette: None, phys_w, phys_h };
    let cache_id = icon_cache_id();

    if let Some(tex) = ctx.data_mut(|d| d.get_temp_mut_or_default::<IconTextureCache>(cache_id).get(key)) {
        return Ok(tex);
    }

    let img = cached_rasterized_icon_image(key, || rasterize_icon(id, eff_weight, phys_w, phys_h))?;
    let options = TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: None,
    };
    let weight_tag = match eff_weight {
        IconWeight::Regular => "regular",
        IconWeight::Fill => "fill",
        IconWeight::Toolbar => "toolbar",
    };
    let tex = ctx.load_texture(format!("curvebook-icon-{}-{weight_tag}-{phys_w}x{phys_h}", id.name()), img, options);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextureCache>(cache_id).insert(key, tex.clone());
    });
    Ok(tex)
}

/// Return (or upload and cache) a multi-slot coloured [`TextureHandle`] for `(id, weight, palette, phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn icon_texture_colored(
    ctx: &Context,
    id: IconId,
    weight: IconWeight,
    palette: IconPalette,
    phys_w: u16,
    phys_h: u16,
) -> Result<TextureHandle, SvgIconError> {
    let eff_weight = id.effective_weight(weight);
    let key = IconCacheKey { target: IconCacheTarget::Icon(id, eff_weight), palette: Some(palette), phys_w, phys_h };
    let cache_id = icon_cache_id();

    if let Some(tex) = ctx.data_mut(|d| d.get_temp_mut_or_default::<IconTextureCache>(cache_id).get(key)) {
        return Ok(tex);
    }

    let img = cached_rasterized_icon_image(key, || rasterize_icon_colored(id, eff_weight, palette, phys_w, phys_h))?;
    let options = TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: None,
    };
    let weight_tag = match eff_weight {
        IconWeight::Regular => "regular",
        IconWeight::Fill => "fill",
        IconWeight::Toolbar => "toolbar",
    };
    let tex = ctx.load_texture(format!("curvebook-icon-pal-{}-{weight_tag}-{phys_w}x{phys_h}", id.name()), img, options);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextureCache>(cache_id).insert(key, tex.clone());
    });
    Ok(tex)
}

fn safe_pixels_per_point(ctx: &Context) -> f32 {
    let ppp = ctx.pixels_per_point();
    if ppp.is_finite() { ppp.clamp_or_lo(0.5, 8.0) } else { 1.0 }
}

/// Compute the exact physical-pixel target dimensions `(phys_w, phys_h)` and pixel-snapped
/// logical painting rectangle inside `rect` for the current `pixels_per_point` (`V6.7`).
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn snap_icon_rect(ctx: &Context, rect: Rect) -> Option<(Rect, u16, u16)> {
    if !rect.is_finite() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let ppp = safe_pixels_per_point(ctx);
    let phys_w = (rect.width() * ppp).round().clamp_or_lo(1.0, f32::from(MAX_ICON_PX)) as u16;
    let phys_h = (rect.height() * ppp).round().clamp_or_lo(1.0, f32::from(MAX_ICON_PX)) as u16;

    let snapped_w_pt = f32::from(phys_w) / ppp;
    let snapped_h_pt = f32::from(phys_h) / ppp;
    let ideal_min_x = rect.center().x - snapped_w_pt * 0.5;
    let ideal_min_y = rect.center().y - snapped_h_pt * 0.5;
    let snapped_min_x = (ideal_min_x * ppp).round() / ppp;
    let snapped_min_y = (ideal_min_y * ppp).round() / ppp;

    let snapped_rect = Rect::from_min_size(pos2(snapped_min_x, snapped_min_y), Vec2::new(snapped_w_pt, snapped_h_pt));
    Some((snapped_rect, phys_w, phys_h))
}

/// Paint `id` at `weight` inside `rect`, rasterized at exact device pixels, placed at a
/// pixel-snapped origin (`V6.7`), and tinted with a single token colour `tint` (`V8.2`).
///
/// # Errors
/// Returns [`SvgIconError`] if SVG parsing or rasterization fails.
pub fn try_paint_icon(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, tint: Color32) -> Result<(), SvgIconError> {
    let Some((paint_rect, phys_w, phys_h)) = snap_icon_rect(painter.ctx(), rect) else {
        return Ok(());
    };
    let tex = icon_texture(painter.ctx(), id, weight, phys_w, phys_h)?;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), paint_rect, uv, tint);
    Ok(())
}

/// Paint `id` at `weight` inside `rect` with single-token `tint`, failing silently on invalid rect.
pub fn paint_icon(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, tint: Color32) {
    let _ = try_paint_icon(painter, rect, id, weight, tint);
}

/// Paint `id` at `weight` centered on `center` with square logical extent `size_pt` and single-token `tint`.
pub fn paint_icon_at(painter: &Painter, center: egui::Pos2, size_pt: f32, id: IconId, weight: IconWeight, tint: Color32) {
    paint_icon(painter, Rect::from_center_size(center, Vec2::splat(size_pt)), id, weight, tint);
}

/// Paint `id` at `weight` inside `rect` using multi-slot [`IconPalette`] (`V8.2`).
///
/// # Errors
/// Returns [`SvgIconError`] if SVG parsing or rasterization fails.
pub fn try_paint_icon_with_palette(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, palette: IconPalette) -> Result<(), SvgIconError> {
    let Some((paint_rect, phys_w, phys_h)) = snap_icon_rect(painter.ctx(), rect) else {
        return Ok(());
    };
    let tex = icon_texture_colored(painter.ctx(), id, weight, palette, phys_w, phys_h)?;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), paint_rect, uv, Color32::WHITE);
    Ok(())
}

/// Paint `id` at `weight` inside `rect` with multi-slot `palette`, failing silently on invalid rect.
pub fn paint_icon_with_palette(painter: &Painter, rect: Rect, id: IconId, weight: IconWeight, palette: IconPalette) {
    let _ = try_paint_icon_with_palette(painter, rect, id, weight, palette);
}

/// Paint `id` at `weight` centered on `center` with square logical extent `size_pt` and multi-slot `palette`.
pub fn paint_icon_with_palette_at(painter: &Painter, center: egui::Pos2, size_pt: f32, id: IconId, weight: IconWeight, palette: IconPalette) {
    paint_icon_with_palette(painter, Rect::from_center_size(center, Vec2::splat(size_pt)), id, weight, palette);
}

/// Parse and rasterize one schematic graph-type thumbnail SVG with `palette` at exact physical pixels.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn rasterize_thumbnail(
    kind: crate::dialogs_canvas::ThumbnailGlyphKind,
    palette: IconPalette,
    phys_w: u16,
    phys_h: u16,
) -> Result<ColorImage, SvgIconError> {
    let parsed = parse_svg_icon(thumbnail_spec(kind).svg)?;
    rasterize_svg_icon_colored(&parsed, palette, phys_w, phys_h)
}

/// Return (or upload and cache) the two-colour [`TextureHandle`] for `(kind, palette, phys_w, phys_h)`.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn thumbnail_texture(
    ctx: &Context,
    kind: crate::dialogs_canvas::ThumbnailGlyphKind,
    palette: IconPalette,
    phys_w: u16,
    phys_h: u16,
) -> Result<TextureHandle, SvgIconError> {
    let key = IconCacheKey { target: IconCacheTarget::Thumbnail(kind), palette: Some(palette), phys_w, phys_h };
    let cache_id = icon_cache_id();

    if let Some(tex) = ctx.data_mut(|d| d.get_temp_mut_or_default::<IconTextureCache>(cache_id).get(key)) {
        return Ok(tex);
    }

    let img = cached_rasterized_icon_image(key, || rasterize_thumbnail(kind, palette, phys_w, phys_h))?;
    let options = TextureOptions {
        magnification: egui::TextureFilter::Linear,
        minification: egui::TextureFilter::Linear,
        wrap_mode: egui::TextureWrapMode::ClampToEdge,
        mipmap_mode: None,
    };
    let tex = ctx.load_texture(format!("curvebook-thumb-{}-{phys_w}x{phys_h}", thumbnail_spec(kind).name), img, options);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<IconTextureCache>(cache_id).insert(key, tex.clone());
    });
    Ok(tex)
}

/// Paint schematic graph-type thumbnail `kind` inside `rect` using the theme's two-colour data palette.
///
/// # Errors
/// Returns [`SvgIconError`] if parsing or rasterization fails.
pub fn try_paint_thumbnail(
    painter: &Painter,
    rect: Rect,
    kind: crate::dialogs_canvas::ThumbnailGlyphKind,
    tokens: &super::Tokens,
) -> Result<(), SvgIconError> {
    let Some((paint_rect, phys_w, phys_h)) = snap_icon_rect(painter.ctx(), rect) else {
        return Ok(());
    };
    let palette = IconPalette::graph_thumbnail(tokens);
    let tex = thumbnail_texture(painter.ctx(), kind, palette, phys_w, phys_h)?;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), paint_rect, uv, Color32::WHITE);
    Ok(())
}

/// Paint schematic graph-type thumbnail `kind` inside `rect`, failing silently on invalid rect.
pub fn paint_thumbnail(painter: &Painter, rect: Rect, kind: crate::dialogs_canvas::ThumbnailGlyphKind, tokens: &super::Tokens) {
    let _ = try_paint_thumbnail(painter, rect, kind, tokens);
}

/// Expose the cached [`egui::TextureId`] for a given `(IconId, IconWeight, phys_w, phys_h)` in tests.
#[cfg(test)]
pub(crate) fn texture_id_for_icon(ctx: &Context, id: IconId, weight: IconWeight, phys_w: u16, phys_h: u16) -> Result<egui::TextureId, SvgIconError> {
    icon_texture(ctx, id, weight, phys_w, phys_h).map(|tex| tex.id())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::egui_shell::Tokens;
    use proptest::prelude::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    fn assert_optional_weight_tracked(repo_root: &std::path::Path, assets_md: &str, name: &str, path: &str, embedded: bool) {
        assert!(path.starts_with("assets/ui/icons/"), "{name}: {path} lives outside assets/ui/icons/");
        assert!(repo_root.join(path).is_file(), "{name}: missing asset {path}");
        assert!(assets_md.contains(&format!("`{path}`")), "{path} missing from ASSETS.md");
        assert!(embedded, "{name} has an asset path {path} without embedded SVG");
    }

    #[test]
    fn registry_ids_are_unique_tracked_in_assets_md_and_rasterize_at_all_dpis() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir.parent().and_then(|p| p.parent()).expect("ui-egui lives under crates/ui-egui");
        let assets_md = std::fs::read_to_string(repo_root.join("ASSETS.md")).expect("read ASSETS.md");

        assert_eq!(ICON_REGISTRY.len(), IconId::ALL.len(), "ICON_REGISTRY and IconId::ALL must match 1:1");
        let mut seen_ids = BTreeSet::new();
        let mut seen_names = BTreeSet::new();

        for &id in IconId::ALL {
            let spec = id.spec();
            assert_eq!(spec.id, id, "IconSpec::id mismatch for {}", spec.name);
            assert!(seen_ids.insert(id), "duplicate IconId {id:?}");
            assert!(seen_names.insert(spec.name), "duplicate icon name {}", spec.name);
            assert!(spec.regular_asset_path.starts_with("assets/ui/icons/"));
            assert!(repo_root.join(spec.regular_asset_path).is_file(), "missing asset {}", spec.regular_asset_path);
            assert!(assets_md.contains(&format!("`{}`", spec.regular_asset_path)), "{} missing from ASSETS.md", spec.regular_asset_path);

            let mut weights = vec![IconWeight::Regular];
            for (path, svg, weight) in
                [(spec.fill_asset_path, spec.fill_svg, IconWeight::Fill), (spec.toolbar_asset_path, spec.toolbar_svg, IconWeight::Toolbar)]
            {
                if let Some(path) = path {
                    assert_optional_weight_tracked(repo_root, &assets_md, spec.name, path, svg.is_some());
                    weights.push(weight);
                }
            }

            for weight in weights {
                let parsed = parse_svg_icon(id.svg_source(weight)).unwrap_or_else(|e| panic!("parse {:?} ({weight:?}): {e}", id));
                assert!(!parsed.commands.is_empty(), "{id:?} ({weight:?}) parsed to zero draw commands");
                for &ppp in &[1.0_f32, 1.5, 2.0] {
                    let px = (16.0 * ppp).round() as u16;
                    let img = rasterize_icon(id, weight, px, px).unwrap_or_else(|e| panic!("rasterize {id:?} ({weight:?}) at {px}px: {e}"));
                    assert_eq!(img.resolution(), [usize::from(px), usize::from(px)]);
                    assert!(img.pixels().iter().any(|p| p.a() > 0), "{id:?} ({weight:?}) at {ppp}x rendered all-transparent");
                    // Alpha mask invariant: premultiplied white mask has r == g == b == a.
                    for p in img.pixels() {
                        assert_eq!([p.r(), p.g(), p.b()], [p.a(), p.a(), p.a()], "alpha mask RGB mismatch for {id:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn parser_skips_invisible_bounding_rect_and_handles_svg_subset_primitives() {
        let svg = r#"
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="-10 -20 120 80" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="square" stroke-linejoin="bevel">
          <title>Subset</title>
          <desc>Exercises every required SVG primitive.</desc>
          <rect x="-10" y="-20" width="120" height="80" fill="none" stroke="none"/>
          <rect x="0" y="0" width="20" height="10" rx="3" ry="5"/>
          <circle cx="40" cy="10" r="8" fill="currentColor" stroke="none"/>
          <ellipse cx="65" cy="10" rx="10" ry="5"/>
          <line x1="0" y1="20" x2="100" y2="20" stroke-linecap="round"/>
          <polyline points="10,30 30,45 50,30" stroke-linejoin="round"/>
          <polygon points="70,30 90,45 75,50" fill="currentColor"/>
          <path d="M5 55 Q15 45 25 55 T45 55"/>
        </svg>"#;

        let parsed = parse_svg_icon(svg).expect("valid SVG subset should parse");
        assert_eq!(parsed.view_box, RectPt { x: -10.0, y: -20.0, width: 120.0, height: 80.0 });
        // Bounding rect skipped -> 7 drawable commands remain.
        assert_eq!(parsed.commands.len(), 7);
        assert!(parsed.commands[0].stroke.is_some());
        assert_eq!(parsed.commands[0].stroke.as_ref().expect("stroke").cap, LineCap::Square);
        assert_eq!(parsed.commands[0].stroke.as_ref().expect("stroke").join, LineJoin::Bevel);
        assert!(parsed.commands[1].fill.is_some() && parsed.commands[1].stroke.is_none());
        assert_eq!(parsed.commands[3].stroke.as_ref().expect("line stroke").cap, LineCap::Round);
        assert!(parsed.commands[3].fill.is_none(), "<line> is never filled");
        assert_eq!(parsed.commands[4].stroke.as_ref().expect("polyline stroke").join, LineJoin::Round);
        assert!(matches!(parsed.commands[5].path.commands.last(), Some(PathCmd::Close)));

        let img = rasterize_svg_icon(&parsed, 48, 32).expect("non-square arbitrary viewBox rasterizes");
        assert_eq!(img.resolution(), [48, 32]);
        assert!(img.pixels().iter().any(|p| p.a() > 0));
    }

    #[test]
    fn svg_icons_upload_once_per_physical_size_snap_to_pixels_and_tint_cleanly() {
        let ctx = Context::default();
        let tint = Tokens::get(&ctx).icon;
        let run_at_dpi = |ppp: f32, size_pt: f32, weight: IconWeight| {
            let mut raw = egui::RawInput::default();
            if let Some(vp) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
                vp.native_pixels_per_point = Some(ppp);
            }
            let mut painted_rect = Rect::NOTHING;
            let mut out = ctx.run_ui(raw, |ui| {
                // Deliberately offset the allocated rect by fractional logical points to verify V6.7 snapping.
                let min = pos2(12.37, 18.61);
                let rect = Rect::from_min_size(min, Vec2::splat(size_pt));
                painted_rect = snap_icon_rect(ui.ctx(), rect).expect("valid rect").0;
                paint_icon(ui.painter(), rect, IconId::BarChart, weight, tint);
            });
            let px = (size_pt * ppp).round() as u16;
            let uploads: Vec<[usize; 2]> = out
                .textures_delta
                .set
                .iter()
                .filter(|(id, _)| **id != egui::TextureId::Managed(0))
                .flat_map(|(_, deltas)| deltas.iter())
                .map(|d| d.image.resolution())
                .collect();
            out.textures_delta.clear();
            let tex_id = texture_id_for_icon(&ctx, IconId::BarChart, weight, px, px).expect("cached texture");
            let mesh = out
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Mesh(m) if m.texture_id == tex_id => Some(m),
                    _ => None,
                })
                .expect("expected icon mesh");
            // Verify pixel-snapped origin and exact 1:1 physical dimensions (V6.7).
            let min_px_x = painted_rect.min.x * ppp;
            let min_px_y = painted_rect.min.y * ppp;
            assert!((min_px_x - min_px_x.round()).abs() < 1e-4, "unsnapped x origin at {ppp}x: {min_px_x}");
            assert!((min_px_y - min_px_y.round()).abs() < 1e-4, "unsnapped y origin at {ppp}x: {min_px_y}");
            assert!((painted_rect.width() * ppp - f32::from(px)).abs() < 1e-4);
            assert!((painted_rect.height() * ppp - f32::from(px)).abs() < 1e-4);
            // Verify single-token tint applied uniformly across mesh vertices.
            assert!(mesh.vertices.iter().all(|v| v.color == tint), "vertex color must equal single token tint");
            (uploads, [usize::from(px), usize::from(px)])
        };

        for &(ppp, size_pt, weight) in &[(1.0_f32, 16.0_f32, IconWeight::Regular), (1.5, 16.0, IconWeight::Regular), (2.0, 20.0, IconWeight::Fill)] {
            let (u1, expected) = run_at_dpi(ppp, size_pt, weight);
            assert_eq!(u1, vec![expected], "first frame at {ppp}x should upload once");
            let (u2, _) = run_at_dpi(ppp, size_pt, weight);
            assert!(u2.is_empty(), "second frame at {ppp}x should reuse cached texture");
        }
    }

    #[test]
    fn hostile_and_malformed_svgs_return_typed_errors() {
        assert_eq!(parse_svg_icon(""), Err(SvgIconError::EmptyInput));
        assert_eq!(parse_svg_icon("   \n\t "), Err(SvgIconError::EmptyInput));

        let huge = format!("<svg viewBox=\"0 0 256 256\">{}</svg>", " ".repeat(MAX_SVG_BYTES + 1));
        assert!(matches!(parse_svg_icon(&huge), Err(SvgIconError::InputTooLarge { .. })));

        assert!(matches!(parse_svg_icon("<g/>"), Err(SvgIconError::MissingRootSvg)));
        assert!(matches!(parse_svg_icon("<svg/>"), Err(SvgIconError::InvalidViewBox { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 -10 10"/>"#), Err(SvgIconError::InvalidViewBox { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><circle r="-1"/></svg>"#), Err(SvgIconError::NegativeDimension { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><path d="L 1 2"/></svg>"#), Err(SvgIconError::InvalidPathData { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><polyline points="1 2 3"/></svg>"#), Err(SvgIconError::InvalidPoints { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><line stroke-linecap="wat"/></svg>"#), Err(SvgIconError::InvalidLineCap { .. })));
        assert!(matches!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><path d="M0 0 L1e300 0"/></svg>"#), Err(SvgIconError::NonFiniteGeometry)));
        assert!(matches!(parse_svg_icon(r#"<!DOCTYPE svg><svg viewBox="0 0 10 10"/>"#), Err(SvgIconError::XmlSyntax { .. })));

        let deep = format!("<svg viewBox=\"0 0 10 10\">{}{}</svg>", "<g>".repeat(MAX_SVG_DEPTH + 2), "</g>".repeat(MAX_SVG_DEPTH + 2));
        assert!(matches!(parse_svg_icon(&deep), Err(SvgIconError::TooDeep { .. })));

        let tiny_vb_huge_stroke =
            parse_svg_icon(r#"<svg viewBox="0 0 0.001 0.001"><line x1="0" y1="0" x2="1" y2="1" stroke="currentColor" stroke-width="100000"/></svg>"#)
                .expect("parses within SVG coord bounds");
        assert!(matches!(rasterize_svg_icon(&tiny_vb_huge_stroke, 32, 32), Err(SvgIconError::StrokeTooWideForTarget { .. })));
        assert!(matches!(rasterize_svg_icon(&tiny_vb_huge_stroke, 0, 16), Err(SvgIconError::InvalidPixelSize { .. })));
    }

    #[test]
    fn graph_thumbnails_are_unique_tracked_in_assets_md_and_rasterize_in_all_themes() {
        use crate::dialogs_canvas::GRAPH_TYPE_OPTIONS;
        use crate::theme::UiThemeMode;

        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let repo_root = manifest_dir.parent().and_then(|p| p.parent()).expect("ui-egui lives under crates/ui-egui");
        let assets_md = std::fs::read_to_string(repo_root.join("ASSETS.md")).expect("read ASSETS.md");

        assert_eq!(THUMBNAIL_REGISTRY.len(), GRAPH_TYPE_OPTIONS.len(), "every GRAPH_TYPE_OPTIONS entry must have its own thumbnail");

        let mut seen_kinds = BTreeSet::new();
        let mut seen_names = BTreeSet::new();
        for opt in GRAPH_TYPE_OPTIONS {
            assert!(seen_kinds.insert(opt.thumbnail), "duplicate ThumbnailGlyphKind {:?} for option {}", opt.thumbnail, opt.id);
            let spec = thumbnail_spec(opt.thumbnail);
            assert_eq!(spec.kind, opt.thumbnail, "thumbnail_spec mismatch for {:?}", opt.thumbnail);
            assert!(seen_names.insert(spec.name), "duplicate thumbnail name {}", spec.name);
            assert!(spec.asset_path.starts_with("assets/ui/thumbnails/"));
            assert!(repo_root.join(spec.asset_path).is_file(), "missing thumbnail asset {}", spec.asset_path);
            assert!(assets_md.contains(&format!("`{}`", spec.asset_path)), "{} missing from ASSETS.md", spec.asset_path);

            let parsed = parse_svg_icon(spec.svg).unwrap_or_else(|e| panic!("parse thumbnail {}: {e}", spec.name));
            assert!(!parsed.commands.is_empty(), "thumbnail {} parsed to zero commands", spec.name);

            for mode in UiThemeMode::ALL {
                let tokens = Tokens::for_mode(mode);
                let pal = IconPalette::graph_thumbnail(&tokens);
                for &ppp in &[1.0_f32, 1.5, 2.0] {
                    let px = (32.0 * ppp).round() as u16;
                    let img = rasterize_thumbnail(opt.thumbnail, pal, px, px)
                        .unwrap_or_else(|e| panic!("rasterize thumbnail {} ({mode:?}) at {px}px: {e}", spec.name));
                    assert_eq!(img.resolution(), [usize::from(px), usize::from(px)]);
                    assert!(img.pixels().iter().any(|p| p.a() > 0), "thumbnail {} rendered all-transparent", spec.name);
                }
            }
        }
    }

    #[test]
    fn parser_resolves_semantic_paint_slots_and_stroke_dasharray() {
        let svg = r#"
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
          <line x1="4" y1="32" x2="60" y2="32" stroke="var(--cb-muted, #888)" stroke-width="4" stroke-dasharray="6 4"/>
          <circle cx="20" cy="24" r="8" fill="var(--cb-primary, #0072B2)"/>
          <circle cx="44" cy="40" r="8" fill="var(--cb-secondary, #D55E00)"/>
        </svg>"#;
        let parsed = parse_svg_icon(svg).expect("multi-slot SVG parses");
        assert_eq!(parsed.commands.len(), 3);
        let st = parsed.commands[0].stroke.as_ref().expect("dashed line stroke");
        assert_eq!(st.slot, PaintSlot::Muted);
        assert_eq!(st.dash_pattern, vec![6.0, 4.0]);
        assert_eq!(parsed.commands[1].fill.expect("primary circle").slot, PaintSlot::Primary);
        assert_eq!(parsed.commands[2].fill.expect("secondary circle").slot, PaintSlot::Secondary);

        let pal = IconPalette::from_colors(Color32::from_rgb(0, 114, 178), Color32::from_rgb(213, 94, 0), Color32::from_rgb(130, 140, 150));
        let img = rasterize_svg_icon_colored(&parsed, pal, 64, 64).expect("colored rasterization");
        assert!(img.pixels().iter().any(|p| p.b() > p.r() && p.a() > 200), "expected blue-dominant primary pixel");
        assert!(img.pixels().iter().any(|p| p.r() > p.b() && p.a() > 200), "expected orange-dominant secondary pixel");

        // Unknown CSS custom property and negative dash lengths are rejected cleanly.
        assert!(parse_svg_icon(r#"<svg viewBox="0 0 10 10"><rect width="5" height="5" fill="var(--unknown)"/></svg>"#).is_err());
        assert!(
            parse_svg_icon(r#"<svg viewBox="0 0 10 10"><line x1="0" y1="0" x2="5" y2="5" stroke="currentColor" stroke-dasharray="-2 4"/></svg>"#)
                .is_err()
        );
    }

    #[test]
    fn graph_sheet_icon_maps_each_plot_family() {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, TableArchetype};

        let col = ColumnTable::new(ColumnDesignHint::default(), 2, 3).expect("create column table");
        let ds = DataSheet::new("data-1", "Data", TableArchetype::Column(col)).expect("create data sheet");
        let make_gs = |kind: GraphKind| {
            let mut gs = GraphSheet::new_uninitialized_for_data("g-test", &ds).expect("create graph sheet");
            gs.spec.kind = kind;
            gs
        };

        assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Survival)), IconId::SurvivalSteps);
        assert_eq!(graph_sheet_icon(&make_gs(GraphKind::PartsOfWhole)), IconId::ChartDonut);
        assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Histogram)), IconId::Histogram);
        assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Grouped)), IconId::BarChart);
        assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap))), IconId::HeatmapGrid);
        assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve))), IconId::DiagnosticPlot);
        assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot))), IconId::BoxWhisker);
        assert_eq!(graph_sheet_icon(&make_gs(GraphKind::Diagnostic(DiagnosticPlotKind::Volcano))), IconId::ScatterDots);
    }

    #[test]
    fn parser_converts_elliptical_arcs_to_cubic_beziers_and_honors_even_odd_fill_rule() {
        // Compact SVG flags (`01` without spaces) plus rotated elliptical arc and even-odd donut hole.
        let svg = r#"
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
          <path fill="currentColor" fill-rule="evenodd" d="M16 2A14 14 0 1 1 15.99 2ZM16 10a6 6 30 010 12a6 6 30 010-12Z"/>
        </svg>"#;
        let parsed = parse_svg_icon(svg).expect("arc + evenodd SVG should parse");
        assert_eq!(parsed.commands.len(), 1);
        assert_eq!(parsed.commands[0].fill.expect("fill").rule, FillRule::EvenOdd);
        assert!(parsed.commands[0].path.commands.iter().any(|c| matches!(c, PathCmd::CubicTo { .. })));

        let img = rasterize_svg_icon(&parsed, 32, 32).expect("rasterize arc donut");
        // Ring pixel at (16, 5) is filled; center hole pixel at (16, 16) stays transparent under evenodd.
        let ring = img.pixels().get(5 * 32 + 16).copied().unwrap_or_default();
        let hole = img.pixels().get(16 * 32 + 16).copied().unwrap_or_default();
        assert!(ring.a() > 200, "expected opaque ring pixel, got alpha={}", ring.a());
        assert_eq!(hole.a(), 0, "expected transparent center hole under evenodd, got alpha={}", hole.a());
    }

    #[test]
    fn toolbar_glyphs_are_single_opaque_primary_silhouettes() {
        // The squint rule (`docs/design-language.md` §8): a toolbar glyph is one full-strength
        // silhouette, so it may paint only the Primary slot at full opacity — no translucent
        // second tone, secondary accent, or muted outline.
        for &id in IconId::ALL.iter().filter(|id| id.has_toolbar()) {
            let parsed = parse_svg_icon(id.svg_source(IconWeight::Toolbar)).unwrap_or_else(|e| panic!("parse {id:?} toolbar glyph: {e}"));
            for cmd in &parsed.commands {
                let fill = cmd.fill.map(|f| (f.slot, f.alpha));
                let stroke = cmd.stroke.as_ref().map(|s| (s.slot, s.alpha));
                for (slot, alpha) in fill.into_iter().chain(stroke) {
                    assert_eq!(slot, PaintSlot::Primary, "{id:?} toolbar glyph paints a non-primary slot");
                    assert!((alpha - 1.0).abs() < f32::EPSILON, "{id:?} toolbar glyph has a translucent layer ({alpha})");
                }
            }
        }

        // Disabled glyphs keep their landmark ink, faded (not greyed); enabled ones paint it at full strength.
        let tokens = Tokens::for_mode(crate::theme::UiThemeMode::Light);
        let on = IconPalette::toolbar_solid(&tokens, ToolbarIconInk::Purple, true, false);
        let off = IconPalette::toolbar_solid(&tokens, ToolbarIconInk::Purple, false, false);
        assert_eq!(on.primary, tokens.icon_ink_purple.to_array());
        assert_eq!(off.primary, tokens.icon_ink_purple.gamma_multiply(TOOLBAR_DISABLED_ALPHA).to_array());
        assert!(on.primary == on.secondary && on.secondary == on.muted, "toolbar palette must be single-colour");

        // Dark and HighContrast lift disabled alpha so dimmed icons remain distinguishable on dark/black chrome.
        let hc_tokens = Tokens::for_mode(crate::theme::UiThemeMode::HighContrast);
        let hc_off = IconPalette::toolbar_solid(&hc_tokens, ToolbarIconInk::Neutral, false, false);
        assert_eq!(
            hc_off.primary,
            hc_tokens.icon_ink_neutral.gamma_multiply(toolbar_disabled_alpha(crate::theme::UiThemeMode::HighContrast)).to_array()
        );
        assert!(hc_off.primary[3] > off.primary[3], "HighContrast disabled alpha must exceed Light disabled alpha");
    }

    proptest! {
        #[test]
        fn hostile_arbitrary_svg_strings_never_panic(raw in ".*") {
            let res = parse_svg_icon(&raw);
            if let Ok(parsed) = res {
                let _ = rasterize_svg_icon(&parsed, 16, 16);
            }
        }

        #[test]
        fn hostile_attribute_fuzzing_never_panics(
            vb in "[0-9a-zA-Z., \\-]{0,40}",
            d in "[MmLlHhVvCcSsQqTtAaZz0-9., \\-eE+]{0,80}",
            pts in "[0-9., \\-a-z]{0,60}",
            sw in "[0-9.\\-a-z]{0,16}",
            rx in "[0-9.\\-a-z]{0,16}",
        ) {
            let svg = format!(
                r#"<svg viewBox="{vb}"><path d="{d}" stroke="currentColor" stroke-width="{sw}"/><rect x="0" y="0" width="20" height="20" rx="{rx}"/><polyline points="{pts}"/></svg>"#
            );
            if let Ok(parsed) = parse_svg_icon(&svg) {
                let _ = rasterize_svg_icon(&parsed, 24, 24);
            }
        }
    }
}
