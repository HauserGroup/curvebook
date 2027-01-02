//! Declarative SVG icon and graph-type thumbnail registries (`docs/design-language.md` §7, §8, V8.1, V8.2, V8.7).

use egui::Color32;

/// Canonical logical-point icon sizes (`docs/design-language.md` V8.1, Uniform 2×N Swiss Grid).
///
/// Every standard Tier-2 toolbar action renders at this single uniform size (`22.0 pt`); double-height
/// `32 pt` anchor icons and `14 pt` inline-label toolbar buttons are permanently retired.
pub const ICON_TOOLBAR_PT: f32 = 22.0;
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

/// Icon weight (`docs/design-language.md` §8, V8.2, V8.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IconWeight {
    /// Outlined (`fill=0`) Material Symbols Rounded `wght=500` (or standardized `24×24`
    /// CurveBook scientific) glyph used at rest across actions, badges, rails, and tabs.
    Regular,
    /// Filled (`fill=1`) weight used strictly for selected/open rails, tabs, and toggles (V8.7).
    Fill,
    /// Single-colour toolbar-band glyph sharing the unified `fill=0` Material Symbols Rounded
    /// `wght=500` family so toolbar and chrome never morph between incompatible icon sets (§8, V8.2).
    Toolbar,
}

/// Flexoki accent ink for toolbar and chrome icons (`docs/design-language.md` §2, V2.2, §8).
///
/// The captioned Uniform 2×N Swiss Grid toolbar keeps ~80% of glyphs `Neutral` (including 100% of
/// utility groups `Home`, `Undo`, `Clipboard`, `Pane`, `Help`, `Insert`, `Text`) and reserves Flexoki
/// ink strictly for the 4 scientific workflow landmark roles (`Cyan` create/import, `Purple` analysis/
/// interpret, `Orange` primary per-sheet `Change`, `Blue` export); `Red` is reserved for hover/press
/// destructive feedback only.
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
    pub const fn color(self, tokens: &crate::tokens::Tokens) -> Color32 {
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
    /// Optional repository-relative path to the toolbar-band glyph (§8, V8.2).
    pub toolbar_asset_path: Option<&'static str>,
    /// Optional embedded toolbar-band glyph (§8, V8.2).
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
        pub const ICON_REGISTRY: &[IconSpec] = &[$(*IconId::$variant.spec()),*];

        impl IconId {
            /// Complete ordered list of all registered icon IDs.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// Look up this icon's declarative [`IconSpec`].
            #[must_use]
            pub const fn spec(self) -> &'static IconSpec {
                match self {
                    $(
                        Self::$variant => &IconSpec {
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
                }
            }
        }
    };
    (@opt_path None) => { None };
    (@opt_path ($p:literal)) => { Some(concat!("assets/ui/icons/", $p)) };
    (@opt_svg None) => { None };
    (@opt_svg ($p:literal)) => { Some(include_str!(concat!("../../../../assets/ui/icons/", $p))) };
}

define_icon_registry! {
    AlignLeft => ("align_left", "material/align_horizontal_left.svg", None, ("material/align_horizontal_left.svg")),
    ArrowUUpLeft => ("arrow_u_up_left", "material/undo.svg", None, ("material/undo.svg")),
    ArrowUUpRight => ("arrow_u_up_right", "material/redo.svg", None, ("material/redo.svg")),
    ArrowsClockwise => ("arrows_clockwise", "material/sync.svg", None, ("material/sync.svg")),
    Axes => ("axes", "axes.svg", None, ("axes.svg")),
    BarChart => ("bar_chart", "bar_chart.svg", ("bar_chart_fill.svg"), ("bar_chart.svg")),
    Bolt => ("bolt", "material/bolt.svg", ("material/bolt-fill.svg"), ("material/bolt.svg")),
    BookOpen => ("book_open", "material/menu_book.svg", ("material/menu_book-fill.svg"), ("material/menu_book.svg")),
    BoxWhisker => ("box_whisker", "material/candlestick_chart.svg", ("material/candlestick_chart-fill.svg"), ("material/candlestick_chart.svg")),
    CaretDoubleLeft => ("caret_double_left", "material/keyboard_double_arrow_left-opsz24.svg", None, None),
    CaretDoubleRight => ("caret_double_right", "material/keyboard_double_arrow_right-opsz24.svg", None, None),
    CaretLeft => ("caret_left", "material/chevron_left-opsz24.svg", None, None),
    CaretRight => ("caret_right", "material/chevron_right-opsz24.svg", None, None),
    ChartDonut => ("chart_donut", "material/donut_small.svg", ("material/donut_small-fill.svg"), None),
    ChartLineUp => ("chart_line_up", "material/show_chart.svg", None, ("material/show_chart.svg")),
    Check => ("check", "material/check-opsz24.svg", None, None),
    CheckCircle => ("check_circle", "material/check_circle.svg", ("material/check_circle-fill.svg"), None),
    CirclesThreePlus => ("circles_three_plus", "material/workspaces.svg", ("material/workspaces-fill.svg"), ("material/workspaces.svg")),
    ClipboardText => ("clipboard_text", "material/content_paste.svg", None, ("material/content_paste.svg")),
    Code => ("code", "material/code.svg", None, None),
    ColumnsPlusRight => ("columns_plus_right", "material/add_column_right.svg", ("material/add_column_right-fill.svg"), ("material/add_column_right.svg")),
    ContingencyGrid => ("contingency_grid", "material/table_view.svg", ("material/table_view-fill.svg"), ("material/table_view.svg")),
    Copy => ("copy", "material/content_copy.svg", ("material/content_copy-fill.svg"), ("material/content_copy.svg")),
    CopySimple => ("copy_simple", "material/file_copy.svg", ("material/file_copy-fill.svg"), ("material/file_copy.svg")),
    Crop => ("crop", "material/crop.svg", None, ("material/crop.svg")),
    Crosshair => ("crosshair", "material/my_location.svg", ("material/my_location-fill.svg"), None),
    CurveBookMark => ("curvebook_mark", "curvebook_mark_duotone.svg", None, None),
    CurveFit => ("curve_fit", "curve_fit.svg", None, ("curve_fit.svg")),
    CurvePlus => ("curve_plus", "material/query_stats.svg", None, ("material/query_stats.svg")),
    DecimalZero => ("decimal_zero", "material/decimal_increase.svg", None, ("material/decimal_increase.svg")),
    DiagnosticPlot => ("diagnostic_plot", "diagnostic_plot.svg", None, None),
    Dice => ("dice", "material/casino.svg", ("material/casino-fill.svg"), ("material/casino.svg")),
    DotsThree => ("dots_three", "material/more_horiz.svg", None, ("material/more_horiz.svg")),
    DotsThreeCircle => ("dots_three_circle", "material/pending.svg", ("material/pending-fill.svg"), None),
    DownloadSimple => ("download_simple", "material/download.svg", None, None),
    ExcludeCell => ("exclude_cell", "material/grid_off.svg", ("material/grid_off-fill.svg"), ("material/grid_off.svg")),
    Export => ("export", "material/ios_share.svg", None, ("material/ios_share.svg")),
    ExportTable => ("export_table", "material/output.svg", None, ("material/output.svg")),
    Eye => ("eye", "material/visibility.svg", ("material/visibility-fill.svg"), ("material/visibility.svg")),
    FilePlus => ("file_plus", "material/note_add.svg", ("material/note_add-fill.svg"), ("material/note_add.svg")),
    FileText => ("file_text", "material/article.svg", ("material/article-fill.svg"), ("material/article.svg")),
    FloppyDisk => ("floppy_disk", "material/save.svg", ("material/save-fill.svg"), ("material/save.svg")),
    FlowArrow => ("flow_arrow", "material/schema.svg", ("material/schema-fill.svg"), ("material/schema.svg")),
    Folder => ("folder", "material/folder.svg", ("material/folder-fill.svg"), None),
    FolderOpen => ("folder_open", "material/folder_open.svg", ("material/folder_open-fill.svg"), ("material/folder_open.svg")),
    Function => ("function", "material/function.svg", None, ("material/function.svg")),
    Funnel => ("funnel", "material/filter_alt.svg", ("material/filter_alt-fill.svg"), ("material/filter_alt.svg")),
    Gear => ("gear", "material/settings.svg", ("material/settings-fill.svg"), ("material/settings.svg")),
    GitFork => ("git_fork", "material/hub.svg", ("material/hub-fill.svg"), ("material/hub.svg")),
    GithubLogo => ("github_logo", "brand/github-logo.svg", None, None),
    Globe => ("globe", "material/language.svg", None, None),
    HeatmapGrid => ("heatmap_grid", "material/grid_on.svg", ("material/grid_on-fill.svg"), ("material/grid_on.svg")),
    Histogram => ("histogram", "histogram.svg", None, ("histogram.svg")),
    House => ("house", "material/home.svg", ("material/home-fill.svg"), ("material/home.svg")),
    Image => ("image", "material/image.svg", ("material/image-fill.svg"), ("material/image.svg")),
    ImportTable => ("import_table", "material/input.svg", None, ("material/input.svg")),
    InfoCircle => ("info_circle", "material/info.svg", ("material/info-fill.svg"), None),
    InfoCircleDoc => ("info_circle_doc", "material/description.svg", ("material/description-fill.svg"), ("material/description.svg")),
    LayoutMosaic => ("layout_mosaic", "material/dashboard.svg", ("material/dashboard-fill.svg"), ("material/dashboard.svg")),
    LettersAbc => ("letters_abc", "material/abc.svg", None, ("material/abc.svg")),
    LineStyle => ("line_style", "line_style.svg", None, ("line_style.svg")),
    Link => ("link", "material/link.svg", None, ("material/link.svg")),
    LinkBreak => ("link_break", "material/link_off.svg", None, None),
    ListBullets => ("list_bullets", "material/format_list_bulleted.svg", None, None),
    ListChecks => ("list_checks", "material/checklist.svg", None, ("material/checklist.svg")),
    ListNumbers => ("list_numbers", "material/format_list_numbered.svg", None, None),
    MagnifyingGlass => ("magnifying_glass", "material/search.svg", None, ("material/search.svg")),
    Mail => ("mail", "mail.svg", None, None),
    Minus => ("minus", "material/remove-opsz24.svg", None, None),
    MinusCircle => ("minus_circle", "material/do_not_disturb_on.svg", ("material/do_not_disturb_on-fill.svg"), ("material/do_not_disturb_on.svg")),
    Note => ("note", "material/sticky_note.svg", ("material/sticky_note-fill.svg"), None),
    PaintRoller => ("paint_roller", "material/format_paint.svg", ("material/format_paint-fill.svg"), ("material/format_paint.svg")),
    PairwiseBrackets => ("pairwise_brackets", "pairwise_brackets.svg", None, ("pairwise_brackets.svg")),
    Palette => ("palette", "material/palette.svg", ("material/palette-fill.svg"), ("material/palette.svg")),
    PcaBiplot => ("pca_biplot", "material/bubble_chart.svg", ("material/bubble_chart-fill.svg"), ("material/bubble_chart.svg")),
    PencilSimple => ("pencil_simple", "material/edit.svg", ("material/edit-fill.svg"), ("material/edit.svg")),
    PlateMap => ("plate_map", "plate_map.svg", ("plate_map_fill.svg"), None),
    Plus => ("plus", "material/add-opsz24.svg", None, None),
    PlusCircle => ("plus_circle", "material/add_circle.svg", ("material/add_circle-fill.svg"), ("material/add_circle.svg")),
    Printer => ("printer", "material/print.svg", ("material/print-fill.svg"), ("material/print.svg")),
    Prohibit => ("prohibit", "material/block.svg", ("material/block-fill.svg"), None),
    PushPin => ("push_pin", "material/keep.svg", ("material/keep-fill.svg"), None),
    Question => ("question", "material/help.svg", ("material/help-fill.svg"), ("material/help.svg")),
    Quotes => ("quotes", "material/history_edu.svg", None, ("material/history_edu.svg")),
    Robot => ("robot", "material/smart_toy.svg", None, ("material/smart_toy.svg")),
    Ruler => ("ruler", "material/straighten.svg", ("material/straighten-fill.svg"), ("material/straighten.svg")),
    Scales => ("scales", "material/balance.svg", None, ("material/balance.svg")),
    ScatterCurve => ("scatter_curve", "material/scatter_plot.svg", ("material/scatter_plot-fill.svg"), ("material/scatter_plot.svg")),
    ScatterDots => ("scatter_dots", "material/grain.svg", None, ("material/grain.svg")),
    Scissors => ("scissors", "material/content_cut.svg", None, ("material/content_cut.svg")),
    SealCheck => ("seal_check", "material/verified.svg", ("material/verified-fill.svg"), ("material/verified.svg")),
    Shapes => ("shapes", "material/category.svg", ("material/category-fill.svg"), ("material/category.svg")),
    Shuffle => ("shuffle", "material/shuffle.svg", None, ("material/shuffle.svg")),
    SidebarRight => ("sidebar_right", "material/right_panel_open.svg", ("material/right_panel_open-fill.svg"), ("material/right_panel_open.svg")),
    SidebarSimple => ("sidebar_simple", "material/left_panel_open.svg", ("material/left_panel_open-fill.svg"), ("material/left_panel_open.svg")),
    Sigma => ("sigma", "material/functions.svg", ("sigma_fill.svg"), ("material/functions.svg")),
    Sliders => ("sliders", "material/tune.svg", None, ("material/tune.svg")),
    Snowflake => ("snowflake", "material/ac_unit.svg", ("snowflake_fill.svg"), ("material/ac_unit.svg")),
    SortAscending => ("sort_ascending", "material/sort.svg", None, None),
    SortAz => ("sort_az", "material/sort_by_alpha.svg", None, ("material/sort_by_alpha.svg")),
    SquareSplitHorizontal => ("square_split_horizontal", "material/vertical_split.svg", ("material/vertical_split-fill.svg"), ("material/vertical_split.svg")),
    SquaresFour => ("squares_four", "material/grid_view.svg", ("material/grid_view-fill.svg"), None),
    Stack => ("stack", "material/flip_to_front.svg", None, ("material/flip_to_front.svg")),
    StackPlus => ("stack_plus", "material/library_add.svg", ("material/library_add-fill.svg"), ("material/library_add.svg")),
    Sticker => ("sticker", "material/sticky_note_2.svg", ("material/sticky_note_2-fill.svg"), ("material/sticky_note_2.svg")),
    SurvivalSteps => ("survival_steps", "survival_steps.svg", None, ("survival_steps.svg")),
    Swap => ("swap", "material/swap_horiz.svg", None, ("material/swap_horiz.svg")),
    SwapVertical => ("swap_vertical", "material/swap_vert.svg", None, ("material/swap_vert.svg")),
    Table => ("table", "material/table.svg", ("material/table-fill.svg"), ("material/table.svg")),
    Tag => ("tag", "material/sell.svg", ("material/sell-fill.svg"), ("material/sell.svg")),
    TextAa => ("text_aa", "material/match_case.svg", None, ("material/match_case.svg")),
    TextAlignLeft => ("text_align_left", "material/format_align_left.svg", None, ("material/format_align_left.svg")),
    TextB => ("text_b", "material/format_bold.svg", None, ("material/format_bold.svg")),
    TextColor => ("text_color", "material/format_color_text.svg", None, ("material/format_color_text.svg")),
    TextDecrease => ("text_decrease", "material/text_decrease.svg", None, ("material/text_decrease.svg")),
    TextH => ("text_h", "material/format_h1.svg", ("material/format_h1-fill.svg"), None),
    TextIncrease => ("text_increase", "material/text_increase.svg", None, ("material/text_increase.svg")),
    TextItalic => ("text_italic", "material/format_italic.svg", None, ("material/format_italic.svg")),
    TextUnderline => ("text_underline", "material/format_underlined.svg", None, ("material/format_underlined.svg")),
    Textbox => ("textbox", "material/text_fields.svg", None, ("material/text_fields.svg")),
    TransformArrow => ("transform_arrow", "transform_arrow.svg", None, ("transform_arrow.svg")),
    Trash => ("trash", "material/delete.svg", ("material/delete-fill.svg"), ("material/delete.svg")),
    TreeStructure => ("tree_structure", "material/account_tree.svg", ("material/account_tree-fill.svg"), ("material/account_tree.svg")),
    ViolinPlot => ("violin_plot", "violin_plot.svg", None, None),
    WarningTriangle => ("warning_triangle", "material/warning.svg", ("material/warning-fill.svg"), None),
    WizardHat => ("wizard_hat", "wizard_hat.svg", None, ("wizard_hat.svg")),
    X => ("x", "material/close-opsz24.svg", None, None),
    XCircle => ("x_circle", "material/cancel.svg", ("material/cancel-fill.svg"), None),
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

/// Declarative descriptor linking a [`ThumbnailGlyphKind`](crate::thumbnail_glyph::ThumbnailGlyphKind)
/// to its tracked two-colour schematic SVG asset (`docs/design-language.md` §7, V8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThumbnailSpec {
    pub kind: crate::thumbnail_glyph::ThumbnailGlyphKind,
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
        pub const THUMBNAIL_REGISTRY: &[ThumbnailSpec] = &[$(*thumbnail_spec(crate::thumbnail_glyph::ThumbnailGlyphKind::$variant)),*];

        /// Look up the [`ThumbnailSpec`] for `kind`.
        #[must_use]
        pub const fn thumbnail_spec(kind: crate::thumbnail_glyph::ThumbnailGlyphKind) -> &'static ThumbnailSpec {
            match kind {
                $(
                    crate::thumbnail_glyph::ThumbnailGlyphKind::$variant => &ThumbnailSpec {
                        kind: crate::thumbnail_glyph::ThumbnailGlyphKind::$variant,
                        name: $name,
                        asset_path: concat!("assets/ui/thumbnails/", $path),
                        svg: include_str!(concat!("../../../../assets/ui/thumbnails/", $path)),
                    },
                )*
            }
        }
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
    GroupedAlignedDot => ("grouped_aligned_dot", "grouped_aligned_dot.svg"),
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

    /// Whether this icon provides a toolbar-band glyph (§8, V8.2).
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
