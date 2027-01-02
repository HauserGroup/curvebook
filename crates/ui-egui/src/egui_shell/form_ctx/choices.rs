//! Choice controls (`radio_grid`, `check_list`, `segmented_row`, disclosures, and dropdowns)
//! for [`FormCtx`], enforcing `I5.7` (`≤ 3` inline radio/checkbox) and `V7.4` (`≤ 4` single-line
//! segmented controls) without ragged multi-row wrapping clouds (`R36.5`).

use std::borrow::Cow;

use egui::{CornerRadius, CursorIcon, FontId, Pos2, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::json;

use crate::egui_shell::ui_kit::{self, ButtonSpec, ButtonWidth, ChoiceRowSpec, SegmentedOption, TermDefinitionSpec, TooltipMode, elided_galley};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, Tokens, widgets};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

use super::FormCtx;

/// Maximum short options permitted on one inline horizontal radio or checkbox row (`I5.7`).
pub(in crate::egui_shell) const MAX_INLINE_CHOICE_OPTIONS: usize = 3;

/// Maximum short options permitted on one single-line segmented control (`V7.4`).
pub(in crate::egui_shell) const MAX_SEGMENTED_OPTIONS: usize = 4;

/// Declarative option item for [`FormCtx::modal_dropdown`].
pub(in crate::egui_shell) struct DropdownItem<'a, T> {
    pub widget_id: Cow<'a, str>,
    pub label: Cow<'a, str>,
    pub value: T,
    pub tooltip: Option<&'a str>,
}

impl<'a, T> DropdownItem<'a, T> {
    /// Construct a dropdown option item.
    #[must_use]
    pub fn new(widget_id: impl Into<Cow<'a, str>>, label: impl Into<Cow<'a, str>>, value: T) -> Self {
        Self { widget_id: widget_id.into(), label: label.into(), value, tooltip: None }
    }

    /// Attach an explicit hover tooltip to this dropdown menu item.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }
}

/// Declarative option item for [`FormCtx::radio_grid`].
pub(in crate::egui_shell) struct RadioItem<'a, T> {
    pub widget_id: Cow<'a, str>,
    pub label: Cow<'a, str>,
    pub value: T,
    pub enablement: ControlEnablement,
    pub tooltip: Option<&'a str>,
    pub term_definition: Option<TermDefinitionSpec<'a>>,
}

impl<'a, T> RadioItem<'a, T> {
    /// Construct an enabled radio option.
    #[must_use]
    pub fn new(widget_id: impl Into<Cow<'a, str>>, label: impl Into<Cow<'a, str>>, value: T) -> Self {
        Self {
            widget_id: widget_id.into(),
            label: label.into(),
            value,
            enablement: ControlEnablement::enabled(),
            tooltip: None,
            term_definition: None,
        }
    }

    /// Override the default enabled state with an explicit [`ControlEnablement`].
    #[must_use]
    pub fn with_enablement(mut self, enablement: ControlEnablement) -> Self {
        self.enablement = enablement;
        self
    }

    /// Attach an explicit hover tooltip.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    /// Attach an in-situ statistical term definition visual scent and drill-up popover (`DP5`, `I5.10`).
    #[must_use]
    pub fn with_definition(mut self, definition: TermDefinitionSpec<'a>) -> Self {
        self.term_definition = Some(definition);
        self
    }
}

/// Declarative button item for [`FormCtx::segmented_row`].
pub(in crate::egui_shell) struct SegmentItem<'a, T> {
    pub widget_id: Cow<'a, str>,
    pub label: Cow<'a, str>,
    pub value: T,
    pub selected: bool,
    pub enablement: ControlEnablement,
    pub tooltip: Option<&'a str>,
    pub term_definition: Option<TermDefinitionSpec<'a>>,
}

impl<'a, T> SegmentItem<'a, T> {
    /// Construct an enabled segmented button option.
    #[must_use]
    pub fn new(widget_id: impl Into<Cow<'a, str>>, label: impl Into<Cow<'a, str>>, value: T, selected: bool) -> Self {
        Self {
            widget_id: widget_id.into(),
            label: label.into(),
            value,
            selected,
            enablement: ControlEnablement::enabled(),
            tooltip: None,
            term_definition: None,
        }
    }

    /// Override the default enabled state with an explicit [`ControlEnablement`].
    #[must_use]
    pub fn with_enablement(mut self, enablement: ControlEnablement) -> Self {
        self.enablement = enablement;
        self
    }

    /// Attach an explicit hover tooltip.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    /// Attach an in-situ statistical term definition visual scent and drill-up popover (`DP5`, `I5.10`).
    #[must_use]
    pub fn with_definition(mut self, definition: TermDefinitionSpec<'a>) -> Self {
        self.term_definition = Some(definition);
        self
    }
}

/// Declarative checkbox item for [`FormCtx::check_list`].
pub(in crate::egui_shell) struct CheckItem<'a, T> {
    pub widget_id: Cow<'a, str>,
    pub label: Cow<'a, str>,
    pub checked: bool,
    pub tag: T,
    pub enablement: ControlEnablement,
    pub tooltip: Option<&'a str>,
    pub term_definition: Option<TermDefinitionSpec<'a>>,
}

impl<'a, T> CheckItem<'a, T> {
    /// Construct an enabled checkbox item.
    #[must_use]
    pub fn new(widget_id: impl Into<Cow<'a, str>>, label: impl Into<Cow<'a, str>>, checked: bool, tag: T) -> Self {
        Self {
            widget_id: widget_id.into(),
            label: label.into(),
            checked,
            tag,
            enablement: ControlEnablement::enabled(),
            tooltip: None,
            term_definition: None,
        }
    }

    /// Override the default enabled state with an explicit [`ControlEnablement`].
    #[must_use]
    pub fn with_enablement(mut self, enablement: ControlEnablement) -> Self {
        self.enablement = enablement;
        self
    }

    /// Attach an explicit hover tooltip.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    /// Attach an in-situ statistical term definition visual scent and drill-up popover (`DP5`, `I5.10`).
    #[must_use]
    pub fn with_definition(mut self, definition: TermDefinitionSpec<'a>) -> Self {
        self.term_definition = Some(definition);
        self
    }
}

/// Resolved non-wrapping layout mode for modal choice groups (`I5.7`, `V7.4`, `V4.11`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::egui_shell) enum ChoiceGroupLayout {
    /// Single horizontal row (`<= cap` and total width fits within available width).
    InlineRow,
    /// Uniform two-column aligned grid (`col_w` per column, `col_gap` between columns).
    AlignedTwoCol { col_w: f32, col_gap: f32 },
    /// Single-column vertical stack aligned on the leading rail.
    VerticalStack,
}

/// Resolve an `I5.7` / `V7.4` compliant layout for a group of choice items so dialog controls
/// never degrade into ragged multi-row wrapping pill clouds.
#[must_use]
pub(in crate::egui_shell) fn resolve_choice_group_layout(
    item_widths: &[f32],
    avail_w: f32,
    inline_cap: usize,
    inline_gap: f32,
    col_gap: f32,
    min_two_col_avail_w: f32,
) -> ChoiceGroupLayout {
    let count = item_widths.len();
    if count == 0 {
        return ChoiceGroupLayout::InlineRow;
    }
    let total_inline_w = item_widths.iter().copied().sum::<f32>() + inline_gap * (count.saturating_sub(1) as f32);
    if count <= inline_cap && total_inline_w <= avail_w {
        return ChoiceGroupLayout::InlineRow;
    }
    let max_item_w = item_widths.iter().copied().fold(0.0_f32, f32::max);
    let col_w = ((avail_w - col_gap) * 0.5).max(48.0);
    let min_two_col_count = if inline_cap == 0 { 2 } else { 4 };
    if count >= min_two_col_count && avail_w >= min_two_col_avail_w && max_item_w <= col_w {
        ChoiceGroupLayout::AlignedTwoCol { col_w, col_gap }
    } else {
        ChoiceGroupLayout::VerticalStack
    }
}

/// Private configuration for [`render_modal_choice_row`].
struct ModalChoiceSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    checked: bool,
    is_radio: bool,
    enablement: &'a ControlEnablement,
    tooltip: Option<&'a str>,
    term_definition: Option<TermDefinitionSpec<'a>>,
}

/// Render one cell of a uniform multi-column choice grid inside an exact `col_w × row_h` box so
/// every column shares a pixel-exact leading alignment rail (`V4.11`), regardless of label length.
fn render_fixed_grid_cell(row_ui: &mut Ui, col_w: f32, row_h: f32, f: impl FnOnce(&mut Ui)) {
    let (cell_rect, _) = row_ui.allocate_exact_size(Vec2::new(col_w, row_h), Sense::hover());
    let mut cell = row_ui.new_child(egui::UiBuilder::new().max_rect(cell_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    cell.set_clip_rect(cell_rect.intersect(row_ui.clip_rect()));
    f(&mut cell);
}

/// Render a self-recording checkbox or radio row inheriting `z_layer` and matching tooltip mode.
fn render_modal_choice_row(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    z_layer: ZLayer,
    tooltip_mode: TooltipMode,
    spec: ModalChoiceSpec<'_>,
) -> bool {
    ui_kit::choice_row_with_definition(
        ui,
        tokens,
        meta,
        ChoiceRowSpec {
            widget_id: spec.widget_id,
            label: spec.label,
            checked: spec.checked,
            is_radio: spec.is_radio,
            enabled: spec.enablement.enabled,
            disabled_reason: spec.enablement.disabled_reason.as_deref(),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer,
            value: json!(spec.checked),
            tooltip_mode,
        },
        spec.tooltip,
        spec.term_definition,
    )
}

/// Render a self-recording modal inline toggle/action button with explicit width strategy (`V3.6`:
/// Ghost at rest when unselected, Toggle when selected).
fn render_modal_seg_btn_sized(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    z_layer: ZLayer,
    tooltip_mode: TooltipMode,
    spec: ModalChoiceSpec<'_>,
    width: ButtonWidth,
) -> (Option<egui::Response>, bool) {
    let ModalChoiceSpec { widget_id, label, checked: selected, enablement, tooltip, term_definition, .. } = spec;
    let role = if selected { ui_kit::ButtonRole::Toggle } else { ui_kit::ButtonRole::Ghost };
    let effective_tip = tooltip.or_else(|| term_definition.map(|d| d.definition));
    ui_kit::button(
        ui,
        tokens,
        Some(meta),
        role,
        ButtonSpec {
            widget_id,
            a11y_selectable: true,
            tooltip: effective_tip,
            width,
            height: tokens.metrics.min_hit_target_pt,
            font_size: tokens.metrics.font_ui_small_pt,
            radius: Some(tokens.metrics.radius_md),
            selected,
            enabled: enablement.enabled,
            value: Some(json!(selected)),
            disabled_reason: enablement.disabled_reason.as_deref(),
            z_layer,
            skip_offscreen: true,
            tooltip_mode,
            domain_help: true,
            ..ButtonSpec::new(label)
        },
    )
}

/// Render a self-recording modal inline toggle/action button sized to its label.
fn render_modal_seg_btn_inner(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    z_layer: ZLayer,
    tooltip_mode: TooltipMode,
    spec: ModalChoiceSpec<'_>,
    reserve_w: f32,
) -> (Option<egui::Response>, bool) {
    let max_w = (ui.available_width() - reserve_w - 2.0).max(32.0);
    render_modal_seg_btn_sized(ui, tokens, meta, z_layer, tooltip_mode, spec, ButtonWidth::FitText { min_w: 24.0, max_w, pad_x: 14.0 })
}

fn measure_choice_row_width(ui: &Ui, tokens: &Tokens, label: &str, has_definition: bool) -> f32 {
    let font = FontId::proportional(tokens.metrics.font_ui_body_pt);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font, tokens.text_primary).size().x;
    let scent_w = if has_definition { tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs } else { 0.0 };
    24.0 + text_w + scent_w
}

fn segmented_labels_fit_single_row(ui: &Ui, tokens: &Tokens, items: &[SegmentItem<'_, impl Sized>], avail_w: f32) -> bool {
    let m = tokens.metrics;
    let inner_w = (avail_w - m.space_xxs * 2.0).max(0.0);
    let small_font = FontId::proportional(m.font_ui_small_pt);
    let total_small: f32 = items
        .iter()
        .map(|it| {
            let text_w = ui.painter().layout_no_wrap(it.label.to_string(), small_font.clone(), tokens.text_primary).size().x;
            (text_w + m.space_sm).max(m.min_hit_target_pt)
        })
        .sum();
    total_small <= inner_w + 0.5
}

/// Collapsed-state badge for [`FormCtx::modal_disclosure_inner`].
enum DisclosureBadge<'a> {
    /// Multi-option independent settings disclosure (`"{label} ({n} modified)"` when `n > 0`).
    ModifiedCount(usize),
    /// Single-select specialist method disclosure (`"{label}: {choice}"` when `Some(choice)`).
    ActiveChoice(Option<&'a str>),
}

impl FormCtx<'_> {
    /// Render a self-recording modal checkbox row.
    pub fn modal_checkbox(&mut self, widget_id: &str, label: &str, checked: bool, enablement: &ControlEnablement) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            self.z_layer,
            self.tooltip_mode(),
            ModalChoiceSpec { widget_id, label, checked, is_radio: false, enablement, tooltip: None, term_definition: None },
        )
    }

    /// Render a self-recording modal checkbox row with an in-situ term definition scent (`DP5`, `I5.10`).
    pub fn modal_checkbox_with_definition(
        &mut self,
        widget_id: &str,
        label: &str,
        checked: bool,
        enablement: &ControlEnablement,
        definition: TermDefinitionSpec<'_>,
    ) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            self.z_layer,
            self.tooltip_mode(),
            ModalChoiceSpec { widget_id, label, checked, is_radio: false, enablement, tooltip: None, term_definition: Some(definition) },
        )
    }

    /// Render a self-recording modal checkbox row with an explicit domain hover tooltip (`R31.10`).
    pub fn modal_checkbox_with_tooltip(
        &mut self,
        widget_id: &str,
        label: &str,
        checked: bool,
        enablement: &ControlEnablement,
        tooltip: &str,
    ) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            self.z_layer,
            self.tooltip_mode(),
            ModalChoiceSpec { widget_id, label, checked, is_radio: false, enablement, tooltip: Some(tooltip), term_definition: None },
        )
    }

    /// Render a self-recording modal radio row.
    pub fn modal_radio(&mut self, widget_id: &str, label: &str, selected: bool, enablement: &ControlEnablement) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            self.z_layer,
            self.tooltip_mode(),
            ModalChoiceSpec { widget_id, label, checked: selected, is_radio: true, enablement, tooltip: None, term_definition: None },
        )
    }

    /// Render a self-recording modal radio row with an explicit domain hover tooltip (`R31.10`).
    pub fn modal_radio_with_tooltip(&mut self, widget_id: &str, label: &str, selected: bool, enablement: &ControlEnablement, tooltip: &str) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            self.z_layer,
            self.tooltip_mode(),
            ModalChoiceSpec { widget_id, label, checked: selected, is_radio: true, enablement, tooltip: Some(tooltip), term_definition: None },
        )
    }

    /// Render a self-recording modal inline toggle/action button.
    pub fn modal_seg_btn(&mut self, widget_id: &str, label: &str, selected: bool, enablement: &ControlEnablement) -> bool {
        render_modal_seg_btn_inner(
            self.ui,
            self.tokens,
            self.meta,
            self.z_layer,
            self.tooltip_mode(),
            ModalChoiceSpec { widget_id, label, checked: selected, is_radio: false, enablement, tooltip: None, term_definition: None },
            0.0,
        )
        .1
    }

    /// Render a self-recording modal inline toggle/action button with an explicit hover tooltip.
    pub fn modal_seg_btn_with_tooltip(
        &mut self,
        widget_id: &str,
        label: &str,
        selected: bool,
        enablement: &ControlEnablement,
        tooltip: &str,
    ) -> bool {
        render_modal_seg_btn_inner(
            self.ui,
            self.tokens,
            self.meta,
            self.z_layer,
            self.tooltip_mode(),
            ModalChoiceSpec { widget_id, label, checked: selected, is_radio: false, enablement, tooltip: Some(tooltip), term_definition: None },
            0.0,
        )
        .1
    }

    /// Render a titled sub-group header inside an expanded disclosure, separating sibling groups
    /// with a quiet divider and `type.section` typography (`I5.8`, `V3.1`, `V5.4`, `V5.8`).
    pub fn disclosure_subgroup_title(&mut self, title: &str, tooltip: Option<&str>, is_first: bool) {
        if !is_first {
            ui_kit::settings_row_divider(self.ui, self.tokens);
        }
        let font = crate::egui_shell::fonts::section_heading_font_id(self.ui.ctx(), self.tokens);
        let resp = self.ui.add(egui::Label::new(egui::RichText::new(title).font(font).color(self.tokens.text_strong)).sense(Sense::hover()));
        if let Some(tip) = tooltip {
            let _ = ui_kit::show_tooltip_with_mode(&resp, self.tokens, ui_kit::TooltipSpec::new(title).with_summary(tip), self.tooltip_mode());
        }
    }

    /// Render a full-width chevron disclosure header (`>` / `v`) for progressive disclosure inside
    /// modal dialogs with an explicit domain hover tooltip (`R31.10`), recording `FrameInspectMeta`
    /// with `expanded` and `modified` state. Returns `true` when clicked.
    pub fn modal_disclosure_with_tooltip(&mut self, widget_id: &str, label: &str, open: bool, modified_count: usize, tooltip: &str) -> bool {
        self.modal_disclosure_inner(widget_id, "button", label, open, DisclosureBadge::ModifiedCount(modified_count), tooltip)
    }

    /// Render a full-width chevron disclosure header (`>` / `v`) for a collapsed single-select
    /// specialist method list (`I5.6`, `R36.13`). When `!open` and `active_choice` is `Some(choice)`,
    /// the header names the active specialist choice via localized `form.disclosure.active_label`
    /// (`"{label}: {choice}"`) instead of a generic `"(1 modified)"` count.
    pub fn modal_method_disclosure_with_tooltip(
        &mut self,
        widget_id: &str,
        label: &str,
        open: bool,
        active_choice: Option<&str>,
        tooltip: &str,
    ) -> bool {
        self.modal_disclosure_inner(widget_id, "button", label, open, DisclosureBadge::ActiveChoice(active_choice), tooltip)
    }

    /// Render a full-width informational chevron disclosure header (`>` / `v`, `V8.3`) using the
    /// exact same visual geometry and AccessKit `Role::DisclosureTriangle` as
    /// [`Self::modal_disclosure_with_tooltip`], recording `FrameInspectMeta` with `role: "disclosure"`.
    pub fn modal_info_disclosure_with_tooltip(&mut self, widget_id: &str, label: &str, open: bool, tooltip: &str) -> bool {
        self.modal_disclosure_inner(widget_id, "disclosure", label, open, DisclosureBadge::ModifiedCount(0), tooltip)
    }

    fn modal_disclosure_inner(
        &mut self,
        widget_id: &str,
        inspect_role: &str,
        label: &str,
        open: bool,
        badge: DisclosureBadge<'_>,
        tooltip: &str,
    ) -> bool {
        let (modified_count, active_choice) = match badge {
            DisclosureBadge::ModifiedCount(n) => (n, None),
            DisclosureBadge::ActiveChoice(choice) => (usize::from(choice.is_some()), choice),
        };
        let tooltip = Some(tooltip);
        let m = self.tokens.metrics;
        self.ui.add_space(m.space_xs);
        let width = self.ui.available_width().max(48.0);
        let height = m.min_hit_target_pt;
        let vis_clip =
            if self.meta.viewport_rect.is_positive() { self.ui.clip_rect().intersect(self.meta.viewport_rect) } else { self.ui.clip_rect() };
        let row_top = self.ui.cursor().top();
        if row_top > vis_clip.bottom() || row_top + height < vis_clip.top() {
            self.ui.allocate_space(Vec2::new(width, height));
            return false;
        }
        let (rect, resp) = self.ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let display_label: Cow<'_, str> = if !open {
            if let Some(choice) = active_choice {
                Cow::Owned(crate::i18n::tr(self.tokens.locale, "form.disclosure.active_label").replace("{label}", label).replace("{choice}", choice))
            } else if modified_count > 0 {
                Cow::Owned(
                    crate::i18n::tr(self.tokens.locale, "form.disclosure.modified_label")
                        .replace("{label}", label)
                        .replace("{n}", &modified_count.to_string()),
                )
            } else {
                Cow::Borrowed(label)
            }
        } else {
            Cow::Borrowed(label)
        };
        let mut ellipsized = false;
        if self.ui.is_rect_visible(rect) {
            ui_kit::paint_hline_snapped(self.ui.painter(), rect.left(), rect.right(), rect.top(), Stroke::new(m.stroke_thin_pt, self.tokens.divider));
            let high_contrast = matches!(self.tokens.mode, crate::theme::UiThemeMode::HighContrast);
            let fill = if resp.is_pointer_button_down_on() {
                self.tokens.pressed_bg
            } else if resp.hovered() {
                self.tokens.hover_bg
            } else {
                egui::Color32::TRANSPARENT
            };
            let stroke = if high_contrast { Stroke::new(m.stroke_thin_pt, self.tokens.divider) } else { Stroke::NONE };
            ui_kit::paint_rect_snapped(self.ui.painter(), rect, CornerRadius::same(m.radius_md), fill, stroke, StrokeKind::Inside);
            if resp.has_focus() {
                ui_kit::paint_focus_ring_snapped(self.ui.painter(), rect, CornerRadius::same(m.radius_md), self.tokens);
            }

            let ppp = self.ui.painter().pixels_per_point();
            let chev_cx = ui_kit::snap_px(rect.left() + m.space_md, ppp);
            let chev_cy = ui_kit::snap_px(rect.center().y, ppp);
            let chev_stroke = Stroke::new(ui_kit::snap_stroke_px(m.stroke_thin_pt * 1.5, ppp), self.tokens.text_muted);
            let is_rtl = crate::i18n::is_rtl_locale(self.tokens.locale);
            if open {
                let p0 = Pos2::new(chev_cx - 3.5, chev_cy - 1.5);
                let p1 = Pos2::new(chev_cx, chev_cy + 2.0);
                let p2 = Pos2::new(chev_cx + 3.5, chev_cy - 1.5);
                self.ui.painter().line_segment([p0, p1], chev_stroke);
                self.ui.painter().line_segment([p1, p2], chev_stroke);
            } else if is_rtl {
                let p0 = Pos2::new(chev_cx + 2.0, chev_cy - 3.5);
                let p1 = Pos2::new(chev_cx - 2.0, chev_cy);
                let p2 = Pos2::new(chev_cx + 2.0, chev_cy + 3.5);
                self.ui.painter().line_segment([p0, p1], chev_stroke);
                self.ui.painter().line_segment([p1, p2], chev_stroke);
            } else {
                let p0 = Pos2::new(chev_cx - 2.0, chev_cy - 3.5);
                let p1 = Pos2::new(chev_cx + 2.0, chev_cy);
                let p2 = Pos2::new(chev_cx - 2.0, chev_cy + 3.5);
                self.ui.painter().line_segment([p0, p1], chev_stroke);
                self.ui.painter().line_segment([p1, p2], chev_stroke);
            }

            let fg = self.tokens.text_strong;
            let text_x = rect.left() + m.space_xl + m.space_xs;
            let max_w = (rect.right() - text_x - m.space_xs).max(16.0);
            let (galley, was_elided) =
                ui_kit::elided_galley(self.ui.painter(), &display_label, FontId::proportional(m.font_ui_body_pt), fg, max_w, false);
            ellipsized = was_elided;
            let text_y = ui_kit::centered_singleline_text_y(self.ui.painter(), rect, &galley);
            self.ui.painter().with_clip_rect(rect).galley(Pos2::new(text_x, text_y), galley, fg);
        }

        let acc_lbl = display_label.to_string();
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, acc_lbl.clone()));
        self.ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(open));
        let tip = tooltip.map(str::trim).filter(|t| !t.is_empty());
        if tip.is_some() || ellipsized {
            let mut spec = ui_kit::TooltipSpec::new(&display_label);
            if let Some(body) = tip {
                spec = spec.with_summary(body);
            }
            let _ = ui_kit::show_tooltip_with_mode(&resp, self.tokens, spec, self.tooltip_mode());
        }
        let value = match active_choice {
            Some(choice) => json!({ "expanded": open, "modified": modified_count, "active_choice": choice }),
            None => json!({ "expanded": open, "modified": modified_count }),
        };
        self.record_modal_entry(
            &resp,
            FrameInspectEntryInput::new(widget_id, inspect_role, &display_label).value(Some(value)).ellipsized(ellipsized),
        );
        resp.clicked()
    }

    /// Render self-recording modal radio options with strict `I5.7` layout guards:
    /// `<= 3` short options that fit on one line stay on one inline row; larger sets or long
    /// translated labels switch automatically to an aligned 2-column grid or vertical stack
    /// (never a ragged multi-row wrapping cloud).
    pub fn radio_grid<'b, T>(&mut self, items: impl IntoIterator<Item = RadioItem<'b, T>>, is_selected: impl Fn(&T) -> bool) -> Option<T> {
        self.radio_grid_inner(items, is_selected, MAX_INLINE_CHOICE_OPTIONS)
    }

    /// Render self-recording modal radio options directly in an aligned 2-column grid (or single
    /// vertical stack on narrow viewports) so sibling subgroups snap to the exact same two
    /// alignment rails even when a subgroup has `<= 3` items (`I5.7`).
    pub fn radio_two_col<'b, T>(&mut self, items: impl IntoIterator<Item = RadioItem<'b, T>>, is_selected: impl Fn(&T) -> bool) -> Option<T> {
        self.radio_grid_inner(items, is_selected, 0)
    }

    fn radio_grid_inner<'b, T>(
        &mut self,
        items: impl IntoIterator<Item = RadioItem<'b, T>>,
        is_selected: impl Fn(&T) -> bool,
        max_inline: usize,
    ) -> Option<T> {
        let items: Vec<RadioItem<'b, T>> = items.into_iter().collect();
        if items.is_empty() {
            return None;
        }
        let m = self.tokens.metrics;
        let avail_w = self.ui.available_width().max(64.0);
        let widths: Vec<f32> =
            items.iter().map(|it| measure_choice_row_width(self.ui, self.tokens, &it.label, it.term_definition.is_some())).collect();
        let layout = resolve_choice_group_layout(&widths, avail_w, max_inline, m.space_md, m.space_lg, 340.0);
        let mut picked = None;
        match layout {
            ChoiceGroupLayout::InlineRow => {
                self.horizontal(|form| {
                    form.ui.spacing_mut().item_spacing.x = m.space_md;
                    for item in items {
                        if render_radio_item(form, &item, is_selected(&item.value)) {
                            picked = Some(item.value);
                        }
                    }
                });
            }
            ChoiceGroupLayout::AlignedTwoCol { col_w, col_gap } => {
                let row_h = m.min_hit_target_pt;
                let tokens = self.tokens;
                let meta = &mut *self.meta;
                let z_layer = self.z_layer;
                let mut iter = items.into_iter();
                while let Some(left) = iter.next() {
                    let right = iter.next();
                    self.ui.horizontal(|row_ui| {
                        row_ui.spacing_mut().item_spacing.x = col_gap;
                        render_fixed_grid_cell(row_ui, col_w, row_h, |cell| {
                            let mut cell_form = FormCtx::new(cell, tokens, meta, z_layer);
                            if render_radio_item(&mut cell_form, &left, is_selected(&left.value)) {
                                picked = Some(left.value);
                            }
                        });
                        if let Some(right_item) = right {
                            render_fixed_grid_cell(row_ui, col_w, row_h, |cell| {
                                let mut cell_form = FormCtx::new(cell, tokens, meta, z_layer);
                                if render_radio_item(&mut cell_form, &right_item, is_selected(&right_item.value)) {
                                    picked = Some(right_item.value);
                                }
                            });
                        }
                    });
                }
            }
            ChoiceGroupLayout::VerticalStack => {
                for item in items {
                    if render_radio_item(self, &item, is_selected(&item.value)) {
                        picked = Some(item.value);
                    }
                }
            }
        }
        picked
    }

    /// Render self-recording segmented options delegating to [`ui_kit::segmented_control`]
    /// (`V3.6`, `V7.1`) for `<= 4` short options that fit on one line, and switching cleanly to a
    /// vertical radio stack when given `> 4` options or long localized labels (`V7.4`).
    pub fn segmented_row<'b, T>(&mut self, items: impl IntoIterator<Item = SegmentItem<'b, T>>) -> Option<T> {
        let items: Vec<SegmentItem<'b, T>> = items.into_iter().collect();
        if items.is_empty() {
            return None;
        }
        let avail_w = self.ui.available_width().max(64.0);
        let any_enabled = items.iter().any(|it| it.enablement.enabled);
        let has_unexplained_partial_disable = any_enabled
            && items.iter().any(|it| !it.enablement.enabled && it.enablement.disabled_reason.as_deref().is_none_or(|s| s.trim().is_empty()));
        if items.len() <= MAX_SEGMENTED_OPTIONS
            && !has_unexplained_partial_disable
            && segmented_labels_fit_single_row(self.ui, self.tokens, &items, avail_w)
        {
            let selected_idx = items.iter().position(|it| it.selected).unwrap_or(usize::MAX);
            let seg_opts: Vec<SegmentedOption<'_>> = items
                .iter()
                .map(|it| SegmentedOption {
                    widget_id: &it.widget_id,
                    label: &it.label,
                    tooltip: it.tooltip.or_else(|| it.term_definition.map(|d| d.definition)),
                    value: Some(json!(it.selected)),
                    disabled_reason: (!it.enablement.enabled).then_some(it.enablement.disabled_reason.as_deref()).flatten(),
                })
                .collect();
            let (chosen, seg_rects) =
                ui_kit::segmented_control_with_rects(self.ui, self.tokens, self.meta, &seg_opts, selected_idx, any_enabled, self.z_layer);
            if items.iter().any(|it| it.term_definition.is_some()) {
                let m = self.tokens.metrics;
                let trig_sz = m.min_hit_target_pt;
                let vis_clip =
                    if self.meta.viewport_rect.is_positive() { self.ui.clip_rect().intersect(self.meta.viewport_rect) } else { self.ui.clip_rect() };
                let row_top = self.ui.cursor().top();
                if row_top >= vis_clip.bottom() || row_top + trig_sz <= vis_clip.top() {
                    self.ui.allocate_space(Vec2::new(avail_w, trig_sz));
                } else {
                    let (strip_rect, _) = self.ui.allocate_exact_size(Vec2::new(avail_w, trig_sz), Sense::hover());
                    let slot_w = (avail_w / (items.len() as f32)).max(trig_sz);
                    let mut min_x = strip_rect.left();
                    for (idx, it) in items.iter().enumerate() {
                        let Some(def) = it.term_definition else {
                            continue;
                        };
                        let ctrl_rect = seg_rects.get(idx).copied().unwrap_or_else(|| {
                            egui::Rect::from_min_size(
                                Pos2::new(strip_rect.left() + slot_w * (idx as f32), strip_rect.top() - trig_sz),
                                Vec2::new(slot_w, trig_sz),
                            )
                        });
                        let ideal_x = (ctrl_rect.center().x - trig_sz * 0.5).max(min_x).min((strip_rect.right() - trig_sz).max(min_x));
                        let cell_rect = egui::Rect::from_min_size(Pos2::new(ideal_x, strip_rect.top()), Vec2::splat(trig_sz));
                        min_x = cell_rect.right() + m.space_xxs;
                        let trigger_wid = format!("{}.info", it.widget_id);
                        let mut cell_ui =
                            self.ui.new_child(egui::UiBuilder::new().max_rect(cell_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
                        cell_ui.set_clip_rect(cell_rect.intersect(self.ui.clip_rect()));
                        let _ = ui_kit::term_definition_trigger(
                            &mut cell_ui,
                            self.tokens,
                            self.meta,
                            ui_kit::TermTriggerSpec {
                                widget_id: &trigger_wid,
                                control_rect: ctrl_rect,
                                def,
                                parent_enabled: it.enablement.enabled,
                                z_layer: self.z_layer,
                            },
                        );
                    }
                }
            }
            return chosen.and_then(|idx| items.into_iter().nth(idx).map(|it| it.value));
        }

        // `> 4` options, long localized labels, or term-definition items fall back to a clean
        // vertical radio stack (`V7.4`, zero resting `Secondary` fills).
        let z_layer = self.z_layer;
        let tip_mode = self.tooltip_mode();
        let mut picked = None;
        for item in items {
            let clicked = render_modal_choice_row(
                self.ui,
                self.tokens,
                self.meta,
                z_layer,
                tip_mode,
                ModalChoiceSpec {
                    widget_id: &item.widget_id,
                    label: &item.label,
                    checked: item.selected,
                    is_radio: true,
                    enablement: &item.enablement,
                    tooltip: item.tooltip,
                    term_definition: item.term_definition,
                },
            );
            if clicked {
                picked = Some(item.value);
            }
        }
        picked
    }

    /// Render inline toggle buttons that fire on every enabled click (including clicking an
    /// already-selected option to toggle it off) and support zero, one, or multiple selected items
    /// simultaneously (`V3.6`: Ghost at rest when unselected, Toggle when selected).
    pub fn toggle_row<'b, T>(&mut self, items: impl IntoIterator<Item = SegmentItem<'b, T>>) -> Option<T> {
        let items: Vec<SegmentItem<'b, T>> = items.into_iter().collect();
        if items.is_empty() {
            return None;
        }
        let tokens = self.tokens;
        let z_layer = self.z_layer;
        let tip_mode = self.tooltip_mode();
        let meta = &mut *self.meta;
        let mut clicked_val = None;
        self.ui.horizontal_wrapped(|ui| {
            for item in items {
                let reserve_w = if item.term_definition.is_some() { tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs } else { 0.0 };
                let (resp_opt, clicked) = render_modal_seg_btn_inner(
                    ui,
                    tokens,
                    meta,
                    z_layer,
                    tip_mode,
                    ModalChoiceSpec {
                        widget_id: &item.widget_id,
                        label: &item.label,
                        checked: item.selected,
                        is_radio: false,
                        enablement: &item.enablement,
                        tooltip: item.tooltip,
                        term_definition: item.term_definition,
                    },
                    reserve_w,
                );
                if let (Some(def), Some(ctrl_resp)) = (item.term_definition, resp_opt.as_ref()) {
                    let trigger_wid = format!("{}.info", item.widget_id);
                    let _ = ui_kit::term_definition_trigger(
                        ui,
                        tokens,
                        meta,
                        ui_kit::TermTriggerSpec {
                            widget_id: &trigger_wid,
                            control_rect: ctrl_resp.rect,
                            def,
                            parent_enabled: item.enablement.enabled,
                            z_layer,
                        },
                    );
                }
                if clicked {
                    clicked_val = Some(item.value);
                }
            }
        });
        clicked_val
    }

    /// Render self-recording modal checkboxes with strict `I5.7` layout guards:
    /// `<= 3` short options that fit on one line stay on one inline row; larger sets or long
    /// translated labels switch automatically to an aligned 2-column grid or vertical stack.
    pub fn check_list<'b, T>(&mut self, items: impl IntoIterator<Item = CheckItem<'b, T>>, mut on_toggle: impl FnMut(T)) {
        let items: Vec<CheckItem<'b, T>> = items.into_iter().collect();
        if items.is_empty() {
            return;
        }
        let m = self.tokens.metrics;
        let avail_w = self.ui.available_width().max(64.0);
        let widths: Vec<f32> =
            items.iter().map(|it| measure_choice_row_width(self.ui, self.tokens, &it.label, it.term_definition.is_some())).collect();
        let max_item_w = widths.iter().copied().fold(0.0_f32, f32::max);
        let three_col_gap = m.space_md;
        let three_col_w = ((avail_w - three_col_gap * 2.0) / 3.0).max(48.0);
        if items.len() >= 7 && avail_w >= 500.0 && max_item_w <= three_col_w {
            let row_h = m.min_hit_target_pt;
            let tokens = self.tokens;
            let meta = &mut *self.meta;
            let z_layer = self.z_layer;
            let mut iter = items.into_iter();
            while let Some(c0) = iter.next() {
                let c1 = iter.next();
                let c2 = iter.next();
                self.ui.horizontal(|row_ui| {
                    row_ui.spacing_mut().item_spacing.x = three_col_gap;
                    for item in [Some(c0), c1, c2].into_iter().flatten() {
                        render_fixed_grid_cell(row_ui, three_col_w, row_h, |cell| {
                            let mut cell_form = FormCtx::new(cell, tokens, meta, z_layer);
                            if render_check_item(&mut cell_form, &item) {
                                on_toggle(item.tag);
                            }
                        });
                    }
                });
            }
            return;
        }
        let layout = resolve_choice_group_layout(&widths, avail_w, MAX_INLINE_CHOICE_OPTIONS, m.space_md, m.space_lg, 360.0);
        match layout {
            ChoiceGroupLayout::InlineRow => {
                self.horizontal(|form| {
                    form.ui.spacing_mut().item_spacing.x = m.space_md;
                    for item in items {
                        if render_check_item(form, &item) {
                            on_toggle(item.tag);
                        }
                    }
                });
            }
            ChoiceGroupLayout::AlignedTwoCol { col_w, col_gap } => {
                let row_h = m.min_hit_target_pt;
                let tokens = self.tokens;
                let meta = &mut *self.meta;
                let z_layer = self.z_layer;
                let mut iter = items.into_iter();
                while let Some(left) = iter.next() {
                    let right = iter.next();
                    self.ui.horizontal(|row_ui| {
                        row_ui.spacing_mut().item_spacing.x = col_gap;
                        render_fixed_grid_cell(row_ui, col_w, row_h, |cell| {
                            let mut cell_form = FormCtx::new(cell, tokens, meta, z_layer);
                            if render_check_item(&mut cell_form, &left) {
                                on_toggle(left.tag);
                            }
                        });
                        if let Some(right_item) = right {
                            render_fixed_grid_cell(row_ui, col_w, row_h, |cell| {
                                let mut cell_form = FormCtx::new(cell, tokens, meta, z_layer);
                                if render_check_item(&mut cell_form, &right_item) {
                                    on_toggle(right_item.tag);
                                }
                            });
                        }
                    });
                }
            }
            ChoiceGroupLayout::VerticalStack => {
                for item in items {
                    if render_check_item(self, &item) {
                        on_toggle(item.tag);
                    }
                }
            }
        }
    }

    /// Render a self-recording modal combobox dropdown (`widgets::dropdown`) with AccessKit labels
    /// and `ZLayer::ModalDropdown` menu items.
    pub fn modal_dropdown<'b, T: Copy + PartialEq>(
        &mut self,
        trigger_wid: &str,
        label: &str,
        display_text: &str,
        width: f32,
        options: &[DropdownItem<'b, T>],
        current: Option<T>,
    ) -> Option<T> {
        let tokens = self.tokens;
        let min_h = tokens.metrics.min_hit_target_pt;
        let eff_width = width.min(self.ui.available_width().max(80.0));
        let tip_mode = self.tooltip_mode();
        let mut picked = None;
        let a11y = format!("{label}: {display_text}");
        let dd = widgets::dropdown(trigger_wid, RichText::new(display_text).size(tokens.metrics.font_ui_small_pt))
            .width(eff_width)
            .height(min_h)
            .emphasized_border(true)
            .accessible_name(a11y)
            .show_ui(self.ui, |popup_ui| {
                let row_w = popup_ui.available_width().max(eff_width - 8.0);
                let row_font = FontId::proportional(tokens.metrics.font_ui_small_pt);
                for opt in options {
                    let is_selected = current == Some(opt.value);
                    let (row_rect, mut row_resp) = popup_ui.allocate_exact_size(Vec2::new(row_w, min_h), Sense::click());
                    widgets::paint_hover_row(
                        popup_ui,
                        row_rect,
                        CornerRadius::same(tokens.metrics.radius_md),
                        row_resp.hovered(),
                        is_selected,
                        tokens,
                    );
                    let fg = if is_selected { tokens.selected_accent_text() } else { tokens.text_primary };
                    let pad_x = tokens.metrics.space_md;
                    let text_x = row_rect.left() + pad_x;
                    let lbl_max_w = (row_rect.right() - pad_x - text_x).max(20.0);
                    let (lbl_galley, elided) = elided_galley(popup_ui.painter(), &opt.label, row_font.clone(), fg, lbl_max_w, false);
                    popup_ui.painter().with_clip_rect(row_rect.shrink(tokens.metrics.space_xxs)).galley(
                        Pos2::new(text_x, row_rect.center().y - lbl_galley.size().y * 0.5),
                        lbl_galley,
                        fg,
                    );
                    if let Some(tip) = opt.tooltip {
                        row_resp = ui_kit::show_tooltip_with_mode(
                            &row_resp,
                            tokens,
                            ui_kit::TooltipSpec::new(opt.label.as_ref()).with_summary(tip),
                            tip_mode,
                        );
                    }
                    let a11y_item = opt.label.to_string();
                    row_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::MenuItem, true, is_selected, a11y_item.clone()));
                    self.meta.record_response(
                        popup_ui,
                        &row_resp,
                        FrameInspectEntryInput {
                            widget_id: &opt.widget_id,
                            role: "menuitem",
                            label: &opt.label,
                            command_id: None,
                            value: Some(json!(is_selected)),
                            enabled: true,
                            disabled_reason: None,
                            z_layer: ZLayer::ModalDropdown,
                            ellipsized: elided,
                            full_label: elided.then_some(opt.label.as_ref()),
                        },
                    );
                    if row_resp.clicked() {
                        picked = Some(opt.value);
                    }
                }
            });
        self.record_modal(&dd.response, trigger_wid, "combobox", label, Some(display_text.to_owned()), true);
        picked
    }
}

fn render_radio_item<T>(form: &mut FormCtx<'_>, item: &RadioItem<'_, T>, active: bool) -> bool {
    let tip_mode = form.tooltip_mode();
    render_modal_choice_row(
        form.ui,
        form.tokens,
        form.meta,
        form.z_layer,
        tip_mode,
        ModalChoiceSpec {
            widget_id: &item.widget_id,
            label: &item.label,
            checked: active,
            is_radio: true,
            enablement: &item.enablement,
            tooltip: item.tooltip,
            term_definition: item.term_definition,
        },
    )
}

fn render_check_item<T>(form: &mut FormCtx<'_>, item: &CheckItem<'_, T>) -> bool {
    let tip_mode = form.tooltip_mode();
    render_modal_choice_row(
        form.ui,
        form.tokens,
        form.meta,
        form.z_layer,
        tip_mode,
        ModalChoiceSpec {
            widget_id: &item.widget_id,
            label: &item.label,
            checked: item.checked,
            is_radio: false,
            enablement: &item.enablement,
            tooltip: item.tooltip,
            term_definition: item.term_definition,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::{ChoiceGroupLayout, MAX_INLINE_CHOICE_OPTIONS, MAX_SEGMENTED_OPTIONS, resolve_choice_group_layout};

    #[test]
    fn choice_group_layout_enforces_inline_caps_and_falls_back_cleanly() {
        // <= 3 short radios/checkboxes stay on one inline row
        assert_eq!(
            resolve_choice_group_layout(&[90.0, 90.0, 90.0], 500.0, MAX_INLINE_CHOICE_OPTIONS, 8.0, 12.0, 340.0),
            ChoiceGroupLayout::InlineRow
        );
        // 4 short radios/checkboxes MUST NOT stay inline (I5.7 cap <= 3): switches to aligned 2-col grid
        assert!(matches!(
            resolve_choice_group_layout(&[90.0, 90.0, 90.0, 90.0], 500.0, MAX_INLINE_CHOICE_OPTIONS, 8.0, 12.0, 340.0),
            ChoiceGroupLayout::AlignedTwoCol { .. }
        ));
        // 3 long translated options exceeding width switch to a clean vertical stack (never ragged wrap)
        assert_eq!(
            resolve_choice_group_layout(&[220.0, 220.0, 220.0], 500.0, MAX_INLINE_CHOICE_OPTIONS, 8.0, 12.0, 340.0),
            ChoiceGroupLayout::VerticalStack
        );
        // <= 4 short segmented options stay on one inline row (V7.4 cap <= 4)
        assert_eq!(
            resolve_choice_group_layout(&[80.0, 80.0, 80.0, 80.0], 500.0, MAX_SEGMENTED_OPTIONS, 4.0, 8.0, 320.0),
            ChoiceGroupLayout::InlineRow
        );
        // 5 segmented options exceed V7.4 cap and switch to aligned 2-col grid (or vertical stack if wide)
        assert!(matches!(
            resolve_choice_group_layout(&[80.0, 80.0, 80.0, 80.0, 80.0], 500.0, MAX_SEGMENTED_OPTIONS, 4.0, 8.0, 320.0),
            ChoiceGroupLayout::AlignedTwoCol { .. }
        ));
        assert_eq!(
            resolve_choice_group_layout(&[260.0, 260.0, 260.0, 260.0, 260.0], 500.0, MAX_SEGMENTED_OPTIONS, 4.0, 8.0, 320.0),
            ChoiceGroupLayout::VerticalStack
        );
    }
}
