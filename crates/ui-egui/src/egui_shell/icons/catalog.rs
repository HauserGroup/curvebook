//! Declarative SVG icon and graph-type thumbnail registries (`docs/design-language.md` §7, §8, V8.1, V8.2, V8.7).

use egui::Color32;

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
    pub const fn color(self, tokens: &crate::egui_shell::Tokens) -> Color32 {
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
                    regular_svg: include_str!(concat!("../../../../../assets/ui/icons/", $reg_path)),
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
    (@opt_svg ($p:literal)) => { Some(include_str!(concat!("../../../../../assets/ui/icons/", $p))) };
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
            Some(GraphicalDataObject::Violin { .. }) | Some(GraphicalDataObject::Raincloud { .. }) => IconId::ViolinPlot,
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
                    svg: include_str!(concat!("../../../../../assets/ui/thumbnails/", $path)),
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
